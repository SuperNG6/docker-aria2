use crate::unix::timestamp;
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
};

macro_rules! log {
    ($level:ident,$category:expr,$($arg:tt)*) => {
        crate::log::line(stringify!($level),$category,format!($($arg)*))
    }
}

fn target(category: &str) -> Option<&'static str> {
    Some(match category {
        "文件移动" | "空间检查" | "移动回退" => "move.log",
        "永久删除" | "重复任务检测" | "重复任务清理" | "控制文件清理" | "分片清理" | "种子删除" => {
            "delete.log"
        }
        "文件回收" | "重名回收" | "分片回收" | "回收失败转删除" => "recycle.log",
        "文件过滤" | "空目录清理" | "过滤规则" | "过滤保护" => "文件过滤日志.log",
        _ => return None,
    })
}

fn clean(text: &str) -> String {
    text.replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\x1b', "\\e")
}

pub fn task(title: &str, gid: &str, count: u64, task: &crate::task::Task, target: bool) {
    let path = task.source.as_path();
    let fields = [
        (
            "任务名称",
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ),
        ("任务 GID", gid.to_owned()),
        ("文件数量", count.to_string()),
        ("下载根目录", "/downloads".into()),
        ("下载目录", task.dir.display().to_string()),
        ("任务位置", path.display().to_string()),
        ("首个文件", task.first.display().to_string()),
    ];
    let color = if target { 33 } else { 31 };
    let mut card =
        format!("\n┌─ \x1b[1;{color}m{title}\x1b[0m ─────────────────────────────────\n");
    for (key, value) in fields {
        card.push_str(&format!(
            "│  \x1b[1;35m{key}\x1b[0m{}{}\n",
            if key == "下载根目录" {
                "  "
            } else {
                "    "
            },
            clean(&value)
        ));
    }
    if target {
        card.push_str(&format!(
            "│  \x1b[1;35m目标目录\x1b[0m    \x1b[1;32m{}\x1b[0m\n",
            clean(&task.target.display().to_string())
        ));
    }
    card.push_str("└─────────────────────────────────────────────────────────\n");
    let _ = io::stdout().write_all(card.as_bytes());
}

fn move_reason(detail: &str) -> &str {
    if let Some(sizes) = detail.strip_prefix("移动检查失败: ")
        && sizes.starts_with("目标磁盘空间不足")
    {
        return sizes;
    }
    if detail.starts_with("目录为软链接: ") {
        "目标目录为软链接"
    } else if detail.contains("Permission denied") {
        "权限不足"
    } else if detail.contains("Read-only file system") {
        "文件系统只读"
    } else if detail.contains("No space left on device") {
        "磁盘空间不足"
    } else if detail.contains("Directory not empty") {
        "目标目录非空"
    } else if detail.starts_with("无法创建目标文件夹") {
        "无法创建目标目录"
    } else {
        "详情见 /config/logs/move.log"
    }
}

/// 终端简述原因，磁盘保留系统命令的原始诊断。
pub fn move_error(category: &str, message: String, detail: &str) {
    emit(
        "ERROR",
        category,
        &format!("{message}（{}）", move_reason(detail)),
        Some(&format!("{message}（{detail}）")),
    );
}

pub fn line(level: &str, category: &str, message: String) {
    emit(level, category, &message, None);
}

fn emit(level: &str, category: &str, message: &str, disk: Option<&str>) {
    let time = timestamp(false);
    let msg = format!("[{category}] {}", clean(message));
    let color = match level {
        "INFO" => 32,
        "WARNING" => 33,
        _ => 31,
    };
    // 成功的逐文件过滤只写磁盘，终端统一显示统计和失败详情。
    if !(level == "INFO" && matches!(category, "文件过滤" | "空目录清理")) {
        let tint = match (level, category) {
            ("ERROR", _) => 31,
            ("WARNING", _) | (_, "移动回退") => 33,
            (_, "种子处理" | "种子删除") => 35,
            _ => 32,
        };
        let mark = match (level, category) {
            ("ERROR", _) => "✗ ",
            ("WARNING", _) => "⚠ ",
            (
                "INFO",
                "文件移动" | "移动回退" | "文件回收" | "重名回收" | "永久删除" | "种子处理"
                | "种子删除",
            ) => "✓ ",
            _ => "",
        };
        // 正文保持默认颜色，仅突出路径。文件名里的控制符已转义。
        let body = match msg.split_once(": /") {
            Some((label, path)) => format!("{label}: \x1b[1;{tint}m/{path}\x1b[0m"),
            None => msg.clone(),
        };
        let line = format!(
            "{time} [\x1b[1;{color}m{level}\x1b[0m] {:pad$}\x1b[1;{color}m{mark}\x1b[0m{body}\n",
            "",
            pad = 7usize.saturating_sub(level.len())
        );
        if level == "INFO" {
            let _ = io::stdout().write_all(line.as_bytes());
        } else {
            let _ = io::stderr().write_all(line.as_bytes());
        }
    }
    if let Some(file) = target(category) {
        let path = Path::new("/config/logs").join(file);
        let msg = disk
            .map(|detail| format!("[{category}] {}", clean(detail)))
            .unwrap_or(msg);
        let record = format!("{time} [{level}] {msg}\n");
        // 日志不可写时只告警，文件操作的成功状态不受影响。
        if OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(record.as_bytes()))
            .is_err()
        {
            let _ = writeln!(
                io::stderr(),
                "{time} [WARNING] [日志写入] 无法写入日志文件: {}",
                path.display()
            );
        }
    }
}
#[test]
fn escapes_only_control_characters() {
    assert_eq!(clean("a\\test\nb\r\x1b"), "a\\test\\nb\\r\\e");
    assert_eq!(target("分片回收"), Some("recycle.log"));
}

#[test]
fn concise_move_diagnostics() {
    assert_eq!(
        move_reason("exit status: 1 mv: cannot move 'x': Permission denied"),
        "权限不足"
    );
    assert_eq!(
        move_reason("移动检查失败: 目标磁盘空间不足，任务大小 2 GiB，可用空间 1 GiB"),
        "目标磁盘空间不足，任务大小 2 GiB，可用空间 1 GiB"
    );
    assert!(move_reason("unexpected mv error").contains("move.log"));
}
