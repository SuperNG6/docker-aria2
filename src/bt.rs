use crate::{
    storage::{move_exact, suffix},
    task::Task,
};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

pub fn valid_hash(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
fn number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
fn positive(s: &str) -> bool {
    number(s) && !s.starts_with('0')
}
fn valid_header(line: &str, name: &str) -> bool {
    let fields: Vec<_> = line.split(' ').collect();
    matches!(fields.as_slice(),["aria2-parts/1",n,a,b,c] if *n==name && number(a)&&number(b)&&positive(c))
}
fn matches_part(path: &Path, hash: &str) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if !name
        .strip_prefix(hash)
        .and_then(|s| s.strip_prefix('.'))
        .is_some_and(positive)
        || !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
    {
        return false;
    }
    let Ok(file) = fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    else {
        return false;
    };
    let mut header = String::new();
    BufReader::new(file.take(160))
        .read_line(&mut header)
        .is_ok()
        && header
            .strip_suffix('\n')
            .is_some_and(|s| valid_header(s, name))
}

/// 同名目录可能包含其他任务的分片。分片失败独立告警，不能改变主文件移动结果。
pub fn parts(task: &Task, hash: Option<&str>, recycle: Option<&Path>) {
    let Some(hash) = hash.filter(|s| valid_hash(s)) else {
        return;
    };
    let dir = suffix(task.source.as_path(), ".aria2.parts");
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let entries = match fs::read_dir(&dir) {
        Ok(v) => v,
        Err(e) => {
            log!(WARNING, "分片清理", "无法读取 {}（{e}）", dir.display());
            return;
        }
    };
    let mut matched = false;
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !matches_part(&path, hash) {
            continue;
        }
        matched = true;
        if let Some(dest) = recycle {
            let folder = suffix(dest, ".aria2.parts");
            let target = folder.join(entry.file_name());
            if !folder.is_symlink()
                && fs::create_dir_all(&folder).is_ok()
                && move_exact(&path, &target, false).is_ok()
            {
                log!(
                    INFO,
                    "分片回收",
                    "已回收 BT 分片 (.aria2.parts): {} -> {}",
                    path.display(),
                    target.display()
                );
            } else {
                log!(
                    WARNING,
                    "分片回收",
                    "BT 分片 (.aria2.parts) 保留在原路径: {}",
                    path.display()
                );
            }
        } else {
            match fs::remove_file(&path) {
                Ok(()) => log!(
                    INFO,
                    "分片清理",
                    "已删除 BT 分片 (.aria2.parts): {}",
                    path.display()
                ),
                Err(e) => log!(
                    WARNING,
                    "分片清理",
                    "无法删除 BT 分片 (.aria2.parts): {}（{e}）",
                    path.display()
                ),
            }
        }
    }
    if matched {
        let _ = fs::remove_dir(dir);
    }
}

pub fn torrent(task: &Task, hash: Option<&str>, mode: &str) -> io::Result<()> {
    let Some(hash) = hash.filter(|s| valid_hash(s)) else {
        return Ok(());
    };
    let source = task.dir.join(format!("{hash}.torrent"));
    if !fs::symlink_metadata(&source).is_ok_and(|m| m.is_file()) {
        return Ok(());
    }
    let backup = Path::new("/config/backup-torrent");
    let named = suffix(Path::new(&task.name), ".torrent");
    let (action, target) = match mode {
        "retain" => return Ok(()),
        "delete" => {
            return fs::remove_file(&source)
                .inspect(|_| {
                    log!(
                        INFO,
                        "种子删除",
                        "已删除 .torrent 文件: {}",
                        source.display()
                    )
                })
                .inspect_err(|e| {
                    log!(
                        ERROR,
                        "种子删除",
                        "删除 .torrent 文件失败: {}（{e}）",
                        source.display()
                    )
                });
        }
        "rename" => ("重命名 .torrent 文件", task.dir.join(named)),
        "backup" => ("备份 .torrent 文件", backup.join(format!("{hash}.torrent"))),
        "backup-rename" => ("重命名并备份 .torrent 文件", backup.join(named)),
        _ => {
            log!(
                WARNING,
                "种子处理",
                "setting.conf 中 handle-torrent 无效，保留原 .torrent 文件"
            );
            return Ok(());
        }
    };
    if target == source {
        return Ok(());
    }
    move_exact(&source, &target, true)
        .inspect(|_| {
            log!(
                INFO,
                "种子处理",
                "{action}: {} -> {}",
                source.display(),
                target.display()
            )
        })
        .inspect_err(|e| {
            log!(
                ERROR,
                "种子处理",
                "{action}失败: {} -> {}（{e}）",
                source.display(),
                target.display()
            )
        })
}

#[test]
fn strict_header() {
    assert!(valid_header("aria2-parts/1 hash.2 0 7 8", "hash.2"));
    for s in [
        "aria2-parts/1 hash.3 0 7 8",
        "aria2-parts/1 hash.2 0 7 0",
        "aria2-parts/1 hash.2 0 7 1 x",
    ] {
        assert!(!valid_header(s, "hash.2"));
    }
}
