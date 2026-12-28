//! 验证可执行入口对错误输入的处理，文件操作使用容器隔离卷测试。
use std::io::Write;
use std::process::{Command, Stdio};
const HELPER: &str = env!("CARGO_BIN_EXE_aria2-helper");

#[test]
fn invalid_worker_never_processes_files() {
    for (count, first, snapshot) in [
        ("-1", "/downloads/movie", "{}"),
        (
            "1",
            "/config/setting.conf",
            r#"{"dir":"/downloads","settings":"move-task=true"}"#,
        ),
        (
            "2",
            "/downloads/completed/movie",
            r#"{"dir":"/downloads","settings":"move-task=true"}"#,
        ),
        ("1", "/downloads/movie", "{"),
    ] {
        let mut child = Command::new(HELPER)
            .args(["worker", "completed", "0123456789abcdef", count, first])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(snapshot.as_bytes());
        let out = child.wait_with_output().unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
    }
}
#[test]
fn unknown_command_fails() {
    let out = Command::new(HELPER).arg("unknown").output().unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}
