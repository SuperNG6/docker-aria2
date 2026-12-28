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
        "永久删除" | "重复任务清理" | "控制文件清理" | "分片清理" | "种子删除" => {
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

pub fn line(level: &str, category: &str, message: String) {
    let time = timestamp(false);
    let msg = format!("[{category}] {}", clean(&message));
    let color = match level {
        "INFO" => 32,
        "WARNING" => 33,
        _ => 31,
    };
    let line = format!("{time} [\x1b[1;{color}m{level}\x1b[0m] {msg}\n");
    if level == "INFO" {
        let _ = io::stdout().write_all(line.as_bytes());
    } else {
        let _ = io::stderr().write_all(line.as_bytes());
    }
    if let Some(file) = target(category) {
        let path = Path::new("/config/logs").join(file);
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
