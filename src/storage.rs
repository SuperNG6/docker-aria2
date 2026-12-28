//! 完成和暂停整理共用一次移动决策。仅返回已确认的落点，交给调用方做后续清理。
use crate::task::TaskPath;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub enum Placement {
    Moved {
        path: PathBuf,
        fallback_reason: Option<String>,
    },
    Failed(String, String),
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

// 沿用镜像中 GNU 工具对目录、硬链接和可用字节的计算，避免对同盘重命名做全树扫描。
fn check_space(source: &Path, dir: &Path) -> io::Result<()> {
    if fs::symlink_metadata(source)?.dev() == fs::metadata(dir)?.dev() {
        return Ok(());
    }
    let required = bytes(Command::new("du").args(["-sb", "--"]).arg(source), 0)?;
    let available = bytes(
        Command::new("df")
            .args(["--output=avail", "-B1", "--"])
            .arg(dir),
        1,
    )?;
    if available < required {
        return Err(io::Error::other(format!(
            "目标磁盘空间不足，需 {required} 字节，可用 {available} 字节"
        )));
    }
    Ok(())
}

fn move_into(source: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("无法创建目标文件夹: {}（{e}）", dir.display()))?;
    check_space(source, dir).map_err(|e| format!("移动检查失败: {e}"))?;
    // -t 强制目标为目录，建目录失败时不能把任务改名为 move-failed。
    let result = Command::new("mv")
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
    let (path, fallback_reason) = match attempt(primary) {
        Ok(path) => (path, None),
        Err(reason) => match attempt(fallback) {
            Ok(path) => (path, Some(reason)),
            Err(second) => return Placement::Failed(reason, second),
        },
    };
    Placement::Moved {
        path,
        fallback_reason,
    }
}

pub fn complete(source: &TaskPath) -> Option<Placement> {
    let path = source.as_path();
    let primary = PathBuf::from("/downloads/completed");
    if path.starts_with(&primary) {
        return None;
    }
    let name = path.file_name()?;
    Some(place(
        &source.target_dir(&primary)?,
        Path::new("/downloads/move-failed"),
        |dir| move_into(path, dir).map(|()| dir.join(name)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_only_after_primary_failure() {
        let first = Path::new("primary");
        let second = Path::new("fallback");
        let result = place(first, second, |dir| {
            assert_eq!(dir, first);
            Ok(dir.join("movie"))
        });
        assert!(
            matches!(result, Placement::Moved {path, fallback_reason: None} if path == first.join("movie"))
        );
        let result = place(first, second, |dir| {
            if dir == first {
                Err("primary".into())
            } else {
                Ok(dir.join("movie"))
            }
        });
        assert!(
            matches!(result, Placement::Moved {path, fallback_reason: Some(reason)} if path == second.join("movie") && reason == "primary")
        );
        let result = place(first, second, |_| Err("failed".into()));
        assert!(matches!(result, Placement::Failed(_, _)));
    }
}
