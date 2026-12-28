//! 完成和暂停整理共用一次移动决策。仅返回已确认的落点，交给调用方做后续清理。
use crate::task::TaskPath;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub enum Placement {
    Moved(PathBuf),
    Fallback(PathBuf),
    Failed(String),
}

fn bytes(command: &mut Command, column: usize) -> io::Result<u64> {
    let result = command.output()?;
    if result.status.success()
        && let Some(value) = String::from_utf8_lossy(&result.stdout)
            .split_whitespace()
            .nth(column)
        && let Ok(n) = value.parse()
    {
        return Ok(n);
    }
    Err(io::Error::other("无法读取磁盘空间信息"))
}

fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    let power = bytes.ilog2() / 10;
    let size = bytes as f64 / (1u64 << (10 * power)) as f64;
    format!("{size:.2} {}", units[power as usize - 1])
}

// 沿用镜像中 GNU 工具对目录、硬链接和可用字节的计算，避免对同盘重命名做全树扫描。
fn check_space(source: &Path, dir: &Path) -> io::Result<()> {
    if fs::symlink_metadata(source)?.dev() == fs::metadata(dir)?.dev() {
        return Ok(());
    }
    log!(
        INFO,
        "移动检查",
        "检测到跨磁盘移动，正在检查 {} 的可用空间",
        dir.display()
    );
    let required = bytes(Command::new("du").args(["-sb", "--"]).arg(source), 0)?;
    let available = bytes(
        Command::new("df")
            .args(["--output=avail", "-B1", "--"])
            .arg(dir),
        1,
    )?;
    let sizes = format!(
        "任务大小 {}，可用空间 {}",
        human_size(required),
        human_size(available)
    );
    if available < required {
        return Err(io::Error::other(format!("目标磁盘空间不足，{sizes}")));
    }
    log!(
        INFO,
        "移动检查",
        "✓ 空间充足，{sizes}。正在跨盘移动，请耐心等待"
    );
    Ok(())
}

fn move_into(source: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("无法创建目标文件夹: {}（{e}）", dir.display()))?;
    check_space(source, dir).map_err(|e| format!("移动检查失败: {e}"))?;
    // -t 强制目标为目录，建目录失败时不能把任务改名为 move-failed。
    let result = Command::new("mv")
        .env("LC_ALL", "C")
        .args(["-f", "-t"])
        .arg(dir)
        .arg("--")
        .arg(source)
        .output()
        .map_err(|e| format!("无法启动 mv: {e}"))?;
    if !result.status.success() {
        let detail = String::from_utf8_lossy(&result.stderr);
        return Err(format!("{} {}", result.status, detail.trim()));
    }
    Ok(())
}

fn place(
    primary: &Path,
    fallback: &Path,
    mut attempt: impl FnMut(&Path) -> Result<PathBuf, String>,
) -> Placement {
    // 回退只改变落点。两处都无法接收任务才算移动失败。
    match attempt(primary) {
        Ok(path) => Placement::Moved(path),
        Err(_) => match attempt(fallback) {
            Ok(path) => Placement::Fallback(path),
            Err(reason) => Placement::Failed(reason),
        },
    }
}

pub fn complete(source: &TaskPath) -> Option<Placement> {
    let path = source.as_path();
    let primary = PathBuf::from("/downloads/completed");
    if path.starts_with(&primary) {
        return None;
    }
    let name = path.file_name()?;
    log!(INFO, "移动准备", "开始移动任务文件: {}", path.display());
    let primary = source.target_dir(&primary)?;
    let fallback = Path::new("/downloads/move-failed");
    Some(place(&primary, fallback, |dir| {
        move_into(path, dir)
            .inspect_err(|why| {
                if dir == primary {
                    crate::log::move_error(
                        "文件移动",
                        format!("文件移动失败: {} -> {}", path.display(), dir.display()),
                        why,
                    );
                    log!(WARNING, "移动准备", "尝试移动至: {}", fallback.display());
                }
            })
            .map(|()| dir.join(name))
    }))
}

use crate::{bt, task::Task, unix::timestamp};

/// 追加后缀时保留非 UTF-8 文件名。
pub fn suffix(path: &Path, ext: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(ext);
    name.into()
}

/// -T 固定最终文件名。回收时禁止覆盖，GNU mv -n 遇到冲突也可能返回零。
pub fn move_exact(src: &Path, dst: &Path, overwrite: bool) -> io::Result<()> {
    let out = Command::new("mv")
        .args([if overwrite { "-fT" } else { "-nT" }, "--"])
        .arg(src)
        .arg(dst)
        .output()?;
    if !overwrite && fs::symlink_metadata(dst).is_ok() && fs::symlink_metadata(src).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Ok(())
}

pub fn control(src: &TaskPath) {
    let path = suffix(src.as_path(), ".aria2");
    match fs::remove_file(&path) {
        Ok(()) => log!(
            INFO,
            "控制文件清理",
            "已删除 .aria2 控制文件: {}",
            path.display()
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => log!(
            ERROR,
            "控制文件清理",
            "删除 .aria2 控制文件失败: {}（{e}）",
            path.display()
        ),
    }
}

pub fn prune(task: &Task) {
    for parent in task.source.as_path().ancestors().skip(1) {
        if parent == task.dir || !parent.starts_with(&task.dir) || TaskPath::new(parent).is_none() {
            break;
        }
        if fs::remove_dir(parent).is_err() {
            break;
        }
        log!(INFO, "父目录清理", "已删除空文件夹: {}", parent.display());
    }
}

pub fn remove(task: &Task, hash: Option<&str>) -> io::Result<()> {
    let src = task.source.as_path();
    match fs::symlink_metadata(src) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(src)?,
        Ok(_) => fs::remove_file(src)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    control(&task.source);
    bt::parts(task, hash, None);
    prune(task);
    Ok(())
}

fn recycle_path(task: &Task) -> io::Result<(PathBuf, bool)> {
    let src = task.source.as_path();
    let name = src
        .file_name()
        .ok_or_else(|| io::Error::other("缺少文件名"))?;
    fs::create_dir_all(&task.target)?;
    let base = task.target.join(name);
    let stamp = timestamp(true);
    for n in 0u64.. {
        let dest = match n {
            0 => base.clone(),
            1 => suffix(&base, &format!(".{stamp}")),
            _ => suffix(&base, &format!(".{stamp}-{}", n - 1)),
        };
        if fs::symlink_metadata(&dest).is_ok() {
            continue;
        }
        match move_exact(src, &dest, false) {
            Ok(()) => return Ok((dest, n != 0)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("无法分配回收文件名"))
}

pub fn recycle(task: &Task, hash: Option<&str>) -> io::Result<()> {
    let src = task.source.as_path();
    if src.starts_with("/downloads/recycle") {
        control(&task.source);
        log!(
            INFO,
            "回收检查",
            "任务已位于 /downloads/recycle 内，不再移动: {}",
            src.display()
        );
        return Ok(());
    }
    match recycle_path(task) {
        Ok((dest, renamed)) => {
            control(&task.source);
            bt::parts(task, hash, Some(&dest));
            prune(task);
            log!(
                INFO,
                if renamed {
                    "重名回收"
                } else {
                    "文件回收"
                },
                "已移至 /downloads/recycle: {} -> {}",
                src.display(),
                dest.display()
            );
            Ok(())
        }
        Err(e) => {
            // 已确认的产品策略仅适用于主文件回收失败，不包括分片或日志失败。
            log!(
                ERROR,
                "文件回收",
                "移动至 /downloads/recycle 失败: {}（{e}）",
                src.display()
            );
            log!(
                WARNING,
                "回收失败转删除",
                "回收失败，将尝试永久删除: {}",
                src.display()
            );
            remove(task, hash)
                .inspect(|_| {
                    log!(
                        WARNING,
                        "回收失败转删除",
                        "移动至 /downloads/recycle 失败，已删除文件: {}",
                        src.display()
                    )
                })
                .inspect_err(|e| {
                    log!(
                        ERROR,
                        "回收失败转删除",
                        "移至 /downloads/recycle 和永久删除均失败: {}（{e}）",
                        src.display()
                    )
                })
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_sizes() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.50 KiB");
        assert_eq!(human_size(1 << 40), "1.00 TiB");
        assert_eq!(human_size(u64::MAX), "16.00 EiB");
    }
    #[test]
    fn fallback_only_after_primary_failure() {
        let first = Path::new("primary");
        let second = Path::new("fallback");
        let result = place(first, second, |dir| {
            assert_eq!(dir, first);
            Ok(dir.join("movie"))
        });
        assert!(matches!(result, Placement::Moved(path) if path == first.join("movie")));
        let result = place(first, second, |dir| {
            if dir == first {
                Err("primary".into())
            } else {
                Ok(dir.join("movie"))
            }
        });
        assert!(matches!(result, Placement::Fallback(path) if path == second.join("movie")));
        let result = place(first, second, |_| Err("failed".into()));
        assert!(matches!(result, Placement::Failed(reason) if reason=="failed"));
    }
}
