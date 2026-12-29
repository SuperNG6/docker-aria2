//! 完成和暂停整理共用一次移动决策。仅返回已确认的落点，交给调用方做后续清理。
use crate::task::{TaskPath, validate_dir};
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
    validate_dir(dir).map_err(|e| e.to_string())?;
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

fn recycle_path(src: &Path, target: &Path, gid: &str) -> io::Result<(PathBuf, bool)> {
    let name = src
        .file_name()
        .ok_or_else(|| io::Error::other("缺少文件名"))?;
    fs::create_dir_all(target)?;
    let base = target.join(name);
    let stamp = timestamp(true);
    let mut dest = base.clone();
    let mut short = false;
    let mut n = 0u64;
    loop {
        match fs::symlink_metadata(&dest) {
            Ok(_) => {}
            // 由目标文件系统判断长度，避免截断多字节文件名或因重名误删。
            Err(e) if !short && e.raw_os_error() == Some(libc::ENAMETOOLONG) => {
                short = true;
                dest = target.join(gid);
                n = 0;
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => match move_exact(src, &dest, false) {
                Ok(()) => return Ok((dest, short || n != 0)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            },
            Err(e) => return Err(e),
        }
        n += 1;
        dest = if short {
            target.join(format!("{gid}-{n}"))
        } else if n == 1 {
            suffix(&base, &format!(".{stamp}"))
        } else {
            suffix(&base, &format!(".{stamp}-{}", n - 1))
        };
    }
}

pub fn recycle(task: &Task, gid: &str, hash: Option<&str>) -> io::Result<()> {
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
    match recycle_path(src, &task.target, gid) {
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
            log!(
                ERROR,
                "文件回收",
                "移动至 /downloads/recycle 失败: {}（{e}）",
                src.display()
            );
            if e.raw_os_error() == Some(libc::ENAMETOOLONG) {
                return Err(e);
            }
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
    fn fallback_link_keeps_source_and_existing_file() {
        let root = std::env::temp_dir().join(format!("aria2-fallback-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let src = root.join("movie");
        let primary = root.join("completed");
        let fallback = root.join("move-failed");
        let saved = root.join("saved");
        fs::write(&src, "new").unwrap();
        fs::write(&primary, "blocked").unwrap();
        fs::create_dir(&saved).unwrap();
        fs::write(saved.join("movie"), "old").unwrap();
        std::os::unix::fs::symlink(&saved, &fallback).unwrap();
        let result = place(&primary, &fallback, |dir| {
            move_into(&src, dir).map(|()| dir.join("movie"))
        });
        assert!(matches!(result, Placement::Failed(reason) if reason.contains("软链接")));
        assert_eq!(fs::read(src).unwrap(), b"new");
        assert_eq!(fs::read(saved.join("movie")).unwrap(), b"old");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recycle_long_names_without_overwriting() {
        let root = std::env::temp_dir().join(format!("aria2-recycle-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let bin = root.join("recycle");
        let gid = "0123456789abcdef";
        let name = "剧".repeat(80);
        let src = root.join(&name);
        fs::write(&src, "old").unwrap();
        assert_eq!(
            recycle_path(&src, &bin, gid).unwrap(),
            (bin.join(&name), false)
        );
        for (dest, data) in [(gid.to_owned(), "first"), (format!("{gid}-1"), "second")] {
            fs::write(&src, data).unwrap();
            assert_eq!(
                recycle_path(&src, &bin, gid).unwrap(),
                (bin.join(dest), true)
            );
            assert!(!src.exists());
        }
        assert_eq!(fs::read(bin.join(&name)).unwrap(), b"old");
        assert_eq!(fs::read(bin.join(gid)).unwrap(), b"first");
        assert_eq!(fs::read(bin.join(format!("{gid}-1"))).unwrap(), b"second");

        // 239 字节仍能放下时间戳，不能提前改用 GID。
        let name = "a".repeat(239);
        let src = root.join(&name);
        fs::write(bin.join(&name), "old").unwrap();
        fs::write(&src, "new").unwrap();
        let (dest, renamed) = recycle_path(&src, &bin, gid).unwrap();
        let actual = dest.file_name().unwrap().as_encoded_bytes();
        assert!(renamed && actual.len() == 255 && actual.starts_with(name.as_bytes()));
        assert_eq!(fs::read(dest).unwrap(), b"new");
        assert_eq!(fs::read(bin.join(name)).unwrap(), b"old");
        fs::remove_dir_all(root).unwrap();
    }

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
