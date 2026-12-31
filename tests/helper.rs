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

#[test]
fn banner_explains_invalid_settings_without_echoing_credentials() {
    let file = std::env::temp_dir().join(format!("aria2-banner-{}.conf", std::process::id()));
    let mut settings = std::fs::File::create_new(&file).unwrap();
    writeln!(
        settings,
        "move-task=treu\nhandle-torrent=https://example.invalid/private\nremove-task=privateToken\nremove-repeat-task=flase"
    )
    .unwrap();
    let out = Command::new(HELPER)
        .arg("banner")
        .arg("root/aria2/conf/aria2.conf.default")
        .arg(&file)
        .env("SECRET", "privateToken")
        .output()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(out.status.success());
    let banner = String::from_utf8(out.stdout).unwrap();
    assert!(banner.contains("move-task=treu") && banner.contains("⚠ 任务配置存在异常"));
    assert!(banner.contains("按 move-task=false 处理"));
    assert!(banner.contains("按 remove-repeat-task=true 处理"));
    assert!(banner.contains("按 remove-task=rmaria 处理"));
    assert!(banner.contains("按 handle-torrent=backup-rename 处理"));
    assert!(banner.contains("remove-task=已隐藏") && banner.contains("handle-torrent=已隐藏"));
    assert!(!banner.contains("✓ 启动配置检查完成"));
    assert!(!banner.contains("privateToken") && !banner.contains("example.invalid"));
}

#[test]
fn banner_shows_actual_setting_names_and_paths() {
    let out = Command::new(HELPER)
        .args([
            "banner",
            "root/aria2/conf/aria2.conf.default",
            "root/aria2/conf/setting.conf",
        ])
        .env("SECRET", "fixture-token")
        .env("BT_MIN_FILE_SIZE", "100MB")
        .env("SMD", "true")
        .env("BT_TRACKER_PROXY", "socks5://private.invalid:1080")
        .env("CTU", "https://private.invalid/list")
        .output()
        .unwrap();
    assert!(out.status.success());
    let banner = String::from_utf8(out.stdout).unwrap();
    assert!(banner.contains("bt-min-file-size=100MB"));
    for entry in include_str!("../root/aria2/conf/setting.conf")
        .lines()
        .filter(|line| line.starts_with(|c: char| c.is_ascii_lowercase()))
    {
        assert!(banner.contains(entry), "缺少 {entry}");
    }
    assert!(
        banner.contains("/config/backup-torrent") && banner.contains("bt-tracker-proxy: [启用]")
    );
    assert!(!banner.contains("private.invalid") && !banner.contains("fixture-token"));
}

#[test]
fn banner_uses_existing_rpc_settings_and_explains_smd() {
    let dir = std::env::temp_dir().join(format!("aria2-legacy-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let conf = dir.join("aria2.conf");
    let settings = dir.join("setting.conf");
    std::fs::write(&conf, "rpc-secure\r\nrpc-secret=oldToken\r\n").unwrap();
    std::fs::write(&settings, "handle-torrent=delete\nremove-task=oldToken\n").unwrap();
    let out = Command::new(HELPER)
        .arg("banner")
        .arg(&conf)
        .arg(&settings)
        .env("SECRET", "")
        .env_remove("BT_MIN_FILE_SIZE")
        .env("SMD", "false")
        .output()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(out.status.success());
    let banner = String::from_utf8(out.stdout).unwrap();
    assert!(banner.contains("RPC协议: HTTPS"));
    assert!(banner.contains("bt-min-file-size=0 [关闭]"));
    assert!(banner.contains("RPC鉴权 (rpc-secret): [已配置]"));
    assert!(banner.contains("remove-task=已隐藏"));
    assert!(!banner.contains("oldToken") && out.stderr.is_empty());
    assert!(banner.contains("handle-torrent=delete"));
    assert!(banner.contains("删除 .torrent [SMD=false，仍处理已有的元数据种子]"));
}

#[test]
fn banner_keeps_file_threshold_unless_overridden() {
    let conf = std::env::temp_dir().join(format!("aria2-bt-{}.conf", std::process::id()));
    let mut file = std::fs::File::create_new(&conf).unwrap();
    write!(file, "bt-min-file-size=1MB\r\n bt-min-file-size = 2MB \r\n").unwrap();
    let mut banner = Command::new(HELPER);
    banner
        .arg("banner")
        .arg(&conf)
        .arg("root/aria2/conf/setting.conf")
        .env_remove("BT_MIN_FILE_SIZE");
    let original = banner.output().unwrap();
    let disabled = banner.env("BT_MIN_FILE_SIZE", "0").output().unwrap();
    let out = banner
        .env("BT_MIN_FILE_SIZE", "privateToken")
        .output()
        .unwrap();
    std::fs::remove_file(conf).unwrap();
    assert!(original.status.success() && disabled.status.success());
    assert!(String::from_utf8_lossy(&original.stdout).contains("bt-min-file-size=2MB"));
    assert!(String::from_utf8_lossy(&disabled.stdout).contains("bt-min-file-size=0 [关闭]"));
    assert!(!out.status.success());
    let diagnostic = String::from_utf8(out.stderr).unwrap();
    assert!(diagnostic.contains("BT_MIN_FILE_SIZE") && diagnostic.contains("100MB"));
    assert!(!diagnostic.contains("privateToken") && out.stdout.is_empty());
}
