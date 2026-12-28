use crate::{
    bt,
    config::Settings,
    filter, rpc,
    storage::{self, Placement},
    task::Task,
};
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread::sleep,
    time::Duration,
};

use crate::init::SETTINGS;
const COMPLETE: &str = "/downloads/completed";
const RECYCLE: &str = "/downloads/recycle";

struct Event<'a> {
    gid: &'a str,
    count: u64,
    task: Task,
    hash: Option<&'a str>,
    settings: Settings,
}

fn resolve<'a>(
    gid: &'a str,
    count: u64,
    first: &Path,
    reply: &'a Value,
    settings: Settings,
    stop: bool,
) -> io::Result<Event<'a>> {
    let dir = reply["dir"]
        .as_str()
        .ok_or_else(|| io::Error::other("缺少下载目录"))?;
    let hash = match &reply["infoHash"] {
        Value::Null => None,
        Value::String(s) if bt::valid_hash(s) => Some(s.as_str()),
        _ => return Err(io::Error::other("任务 infoHash 无效")),
    };
    let task = Task::resolve(
        Path::new(dir),
        first,
        count,
        hash.is_some(),
        Path::new(if stop { RECYCLE } else { COMPLETE }),
    )
    .ok_or_else(|| {
        log!(ERROR, "任务路径", "GID:{gid} GET TASK PATH ERROR!");
        io::Error::other("任务路径无效")
    })?;
    task.validate_dirs()?;
    Ok(Event {
        gid,
        count,
        task,
        hash,
        settings,
    })
}

impl Event<'_> {
    fn torrent(&self) -> io::Result<()> {
        bt::torrent(&self.task, self.hash, self.settings.torrent())
    }

    fn card(&self, title: &str, target: bool) {
        crate::log::task(title, self.gid, self.count, &self.task, target);
    }

    fn start(&self) -> io::Result<()> {
        if !self.settings.dedup() || !self.task.completed_dir.as_ref().is_some_and(|d| d.is_dir()) {
            return Ok(());
        }
        let src = self.task.source.as_path().display();
        log!(
            WARNING,
            "重复任务检测",
            "发现同名已完成目录，清理重复任务: {src}"
        );
        let _ = self.torrent();
        storage::remove(&self.task, self.hash)
            .inspect_err(|e| log!(ERROR, "重复任务清理", "重复任务文件删除失败: {src}（{e}）"))?;
        log!(
            INFO,
            "重复任务清理",
            "重复任务清理完成（GID={}）: {src}",
            self.gid
        );
        sleep(Duration::from_secs(3));
        if !rpc::call("aria2.remove", &[json!(self.gid)])
            .is_ok_and(|v| v.as_str() == Some(self.gid))
        {
            log!(
                WARNING,
                "重复任务清理",
                "本地文件已清理，但 RPC 取消任务失败（GID={}），可能继续下载",
                self.gid
            );
        }
        Ok(())
    }

    fn stop(&self) -> io::Result<()> {
        let task = &self.task;
        let src = task.source.as_path();
        // 去重后 aria2 可能在 RPC 移除前再次写入控制文件。
        if !src.try_exists()? {
            storage::control(&task.source);
            return Ok(());
        }
        let result = match self.settings.remove() {
            "rmaria" => {
                storage::control(&task.source);
                Ok(())
            }
            "recycle" => {
                self.card("♻ 任务停止 · 移入回收站", true);
                storage::recycle(task, self.hash)
            }
            "delete" => {
                self.card("🗑 任务停止 · 永久删除", false);
                storage::remove(task, self.hash)
                    .inspect(|_| log!(INFO, "永久删除", "文件删除成功: {}", src.display()))
                    .inspect_err(|e| {
                        log!(ERROR, "永久删除", "文件删除失败: {}（{e}）", src.display())
                    })
            }
            _ => {
                log!(WARNING, "配置", "未知的停止策略，保留原文件和种子");
                return Ok(());
            }
        };
        result.and(self.torrent())
    }

    fn finish(&self, paused: bool) -> io::Result<()> {
        let t = &self.task;
        let src = t.source.as_path();
        let enabled = if paused {
            true
        } else {
            match self.settings.movement() {
                "true" => true,
                "dmof" => !(t.dir == Path::new("/downloads") && self.count == 1),
                "false" => false,
                _ => {
                    log!(WARNING, "配置", "未知的移动策略，保留原文件");
                    return Ok(());
                }
            }
        };
        let moving = enabled && !src.starts_with(COMPLETE);
        let result = if moving {
            self.card(
                if paused {
                    "⏸ 任务暂停 · 移动文件"
                } else {
                    "📦 任务完成 · 移动文件"
                },
                true,
            );
            self.move_files()
        } else {
            if enabled {
                log!(
                    INFO,
                    "移动检查",
                    "任务已位于 completed 内，不再移动: {}",
                    src.display()
                );
            }
            Ok(())
        };
        // 进入终结整理后，移动结果只决定文件落点，不影响控制文件和分片清理。
        storage::control(&t.source);
        bt::parts(t, self.hash, None);
        if moving && result.is_ok() {
            storage::prune(t);
        }
        result
    }

    fn move_files(&self) -> io::Result<()> {
        let t = &self.task;
        let src = t.source.as_path();
        if self.settings.filter() {
            filter::apply(&t.source, self.settings.empty_dirs());
        }
        let result =
            storage::complete(&t.source).ok_or_else(|| io::Error::other("无法确认移动结果"))?;
        let failed = |why: &str| {
            log!(
                ERROR,
                "文件移动",
                "文件移动失败: {} -> {}（{why}）",
                src.display(),
                t.target.display()
            )
        };
        match result {
            Placement::Moved {
                path,
                fallback_reason,
            } => {
                if let Some(reason) = fallback_reason {
                    failed(&reason);
                    log!(
                        INFO,
                        "移动回退",
                        "已将文件移动至: {} -> {}",
                        src.display(),
                        path.display()
                    );
                } else {
                    log!(
                        INFO,
                        "文件移动",
                        "已移动文件至目标文件夹: {} -> {}",
                        src.display(),
                        path.display()
                    );
                }
            }
            Placement::Failed(primary, second) => {
                failed(&primary);
                log!(
                    ERROR,
                    "移动回退",
                    "移动到 /downloads/move-failed 依然失败: {}（{second}）",
                    src.display()
                );
                return Err(io::Error::other(format!(
                    "任务移动失败，请检查原位置: {}",
                    src.display()
                )));
            }
        }
        Ok(())
    }

    fn pause(mut self) -> io::Result<()> {
        log!(INFO, "暂停任务", "30 秒后确认暂停状态（GID={}）", self.gid);
        sleep(Duration::from_secs(30));
        self.settings = Settings::load(Path::new(SETTINGS))?;
        if !self.settings.pause() {
            log!(
                INFO,
                "暂停任务",
                "暂停移动已关闭，取消整理（GID={}）",
                self.gid
            );
            return Ok(());
        }
        let lock = File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(format!("/tmp/aria2-pause-{}.lock", self.gid))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(()),
            Err(fs::TryLockError::Error(e)) => return Err(e),
        }
        if !self.task.source.as_path().try_exists()? {
            return Ok(());
        }
        let state = rpc::status(self.gid).inspect_err(|_| {
            log!(
                WARNING,
                "暂停任务",
                "无法确认暂停任务状态，跳过移动（GID={}）",
                self.gid
            )
        })?;
        if state["status"] != "paused"
            || state["dir"]
                .as_str()
                .and_then(|s| crate::task::normalize(Path::new(s)))
                .as_ref()
                != Some(&self.task.dir)
            || state["infoHash"].as_str() != self.hash
        {
            log!(
                INFO,
                "暂停任务",
                "任务已恢复或已变更，跳过移动（GID={}）",
                self.gid
            );
            return Ok(());
        }
        self.task.validate_dirs()?;
        // 两项独立执行，即使移动失败也按策略处理种子。
        let result = self.finish(true);
        result.and(self.torrent())
    }
}

/// 子进程由 s6 回收，沿用入口校验时的快照。管道中不传环境变量、令牌或完整 RPC 响应。
fn dispatch(kind: &str, event: &Event) -> io::Result<()> {
    spawn_worker(kind, event).inspect_err(|e| {
        log!(
            ERROR,
            "后台整理",
            "无法交接 {kind} 任务，GID={}，文件整理未完成（{e}）",
            event.gid
        )
    })
}
fn spawn_worker(kind: &str, event: &Event) -> io::Result<()> {
    let data =
        json!({"dir":event.task.dir,"infoHash":event.hash,"settings":event.settings.snapshot()});
    let mut child = Command::new(env::current_exe()?)
        .args(["worker", kind, event.gid, &event.count.to_string()])
        .arg(&event.task.first)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut pipe = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("无法传递事件"))?;
    pipe.write_all(&serde_json::to_vec(&data)?)?;
    Ok(())
}

pub fn run(kind: &str, args: &[OsString], worker: bool) -> io::Result<()> {
    let [gid, count, first] = args else {
        if args.len() < 3 {
            return Ok(());
        }
        return Err(io::Error::other("事件参数数量异常"));
    };
    let gid = gid
        .to_str()
        .filter(|g| g.len() == 16 && g.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("GID 无效"))?;
    let count = count
        .to_str()
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or_else(|| io::Error::other("文件数无效"))?;
    if count == 0 || first.is_empty() {
        return Ok(());
    }
    if worker {
        let data: Value = serde_json::from_reader(io::stdin().take(1024 * 1024))?;
        let settings = Settings::from_snapshot(
            data["settings"]
                .as_str()
                .ok_or_else(|| io::Error::other("缺少设置快照"))?,
        )?;
        let event = resolve(gid, count, first.as_ref(), &data, settings, false)?;
        return match kind {
            "completed" => event.finish(false),
            "pause" => event.pause(),
            _ => Err(io::Error::other("未知后台事件")),
        };
    }
    let settings = Settings::load(Path::new(SETTINGS))?;
    if kind == "pause" && !settings.pause() {
        return Ok(());
    }
    let reply = rpc::status(gid).inspect_err(|e| log!(ERROR, "RPC", "GID={gid} {e}"))?;
    if reply["status"] == "error" {
        return Ok(());
    }
    let event = resolve(gid, count, first.as_ref(), &reply, settings, kind == "stop")?;
    match kind {
        "start" => event.start(),
        "stop" => event.stop(),
        "completed" => {
            dispatch(kind, &event)?;
            event.torrent()
        }
        "pause" => dispatch(kind, &event),
        _ => Err(io::Error::other("未知事件")),
    }
}

#[cfg(test)]
pub fn test_finish(task: Task, hash: &str) -> io::Result<()> {
    Event {
        gid: "0000000000000000",
        count: 2,
        task,
        hash: Some(hash),
        settings: Settings::from_snapshot("move-task=true")?,
    }
    .finish(false)
}
