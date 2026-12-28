//! 检查 Rust 和 Shell 之间的实际数据格式及错误传播。
use std::process::Command;

const HELPER: &str = env!("CARGO_BIN_EXE_aria2-helper");

#[test]
fn fields_preserve_newlines_and_empty_directory() {
    let result = Command::new(HELPER)
        .args([
            "resolve",
            "/downloads/./",
            "/downloads/a\nb\n",
            "1",
            "null",
            "/downloads/completed",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        result.stdout,
        b"/downloads\0/downloads/a\nb\n\0/downloads/a\nb\n\0/downloads/completed\0a\nb\n\0\0"
    );
}

#[test]
fn invalid_paths_return_no_partial_data() {
    for (file, count) in [
        ("/downloads/completed/a", "2"),
        ("/config/setting.conf", "1"),
        ("/downloads/a", "-1"),
    ] {
        let result = Command::new(HELPER)
            .args([
                "resolve",
                "/downloads",
                file,
                count,
                "null",
                "/downloads/recycle",
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn shell_rejects_failed_or_incomplete_output() {
    // 即使字段齐全，进程最终失败也不能用其中的值覆盖已加载的配置。
    let result = Command::new("bash")
        .arg("-c")
        .arg(
            r#"
            . root/aria2/scripts/lib/log.sh
            . root/aria2/scripts/lib/config.sh
            MOVE=dmof
            aria2-helper() { printf '%s\0' delete true true true delete true true; return 1; }
            if LOAD_CONF || [[ $MOVE != dmof ]]; then exit 1; fi
            aria2-helper() { printf '%s\0' delete true; }
            if LOAD_CONF || [[ $MOVE != dmof ]]; then exit 1; fi
        "#,
        )
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stderr)
            .matches("无法读取配置")
            .count(),
        2
    );
}
