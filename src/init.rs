use crate::{config::Settings, rpc, tracker, var};
use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

pub const CONF: &str = "/config/aria2.conf";
pub const SETTINGS: &str = "/config/setting.conf";
pub fn prepare() -> io::Result<()> {
    for dir in [
        "/config/ssl",
        "/config/logs",
        "/config/backup-torrent",
        "/downloads/completed",
        "/downloads/recycle",
    ] {
        fs::create_dir_all(dir)?;
    }
    for (src, dst) in [
        ("aria2.conf.default", CONF),
        ("文件过滤.conf", "/config/文件过滤.conf"),
    ] {
        if !Path::new(dst).try_exists()? {
            fs::copy(Path::new("/aria2/conf").join(src), dst)?;
        }
    }
    Settings::upgrade(Path::new(SETTINGS))
        .inspect_err(|_| log!(ERROR, "配置", "无法更新配置 {SETTINGS}，保留原文件"))?;
    for name in [
        "aria2.session",
        "dht.dat",
        "logs/move.log",
        "logs/delete.log",
        "logs/recycle.log",
        "logs/文件过滤日志.log",
    ] {
        let path = Path::new("/config").join(name);
        if !path.try_exists()? {
            fs::File::create_new(path)?;
        }
    }
    Ok(())
}
pub fn allocation() -> String {
    match var("FA", "").as_str() {
        v @ ("falloc" | "trunc" | "prealloc" | "none") => v.to_owned(),
        _ => "falloc".into(),
    }
}
pub fn option<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().rev().find_map(|line| {
        let (k, v) = line.split_once('=').unwrap_or((line, ""));
        (k.trim() == key).then(|| v.trim())
    })
}
/// 新旧卷均默认使用持久化历史。已经存在的配置键（包括显式空值）必须保留。
pub fn history_default_arg(text: &str) -> Option<&'static str> {
    option(text, "download-history-db")
        .is_none()
        .then_some("--download-history-db=/config/download-history.db")
}
/// 横幅和命令行只接收安全的阈值格式，数值范围交给 aria2c 校验。
pub fn bt_min_file_size(value: &str) -> io::Result<&str> {
    if value == "0" {
        return Ok("0");
    }
    if let Some(mb) = value.strip_suffix("MB")
        && !mb.is_empty()
        && mb.bytes().all(|b| b.is_ascii_digit())
    {
        return Ok(if mb.trim_start_matches('0').is_empty() {
            "0"
        } else {
            value
        });
    }
    Err(io::Error::other(
        "请检查 BT_MIN_FILE_SIZE 或 /config/aria2.conf 中的 bt-min-file-size，填写整数加大写 MB（如 100MB），或填 0 关闭",
    ))
}
pub fn secure(text: &str) -> bool {
    option(text, "rpc-secure")
        .is_some_and(|s| s.is_empty() || s.split('#').next().is_some_and(|v| v.trim() == "true"))
}
/// aria2c 只在 SECRET 非空时收到命令行覆盖，其他 RPC 客户端沿用相同优先级。
pub fn rpc_secret<'a>(secret: &'a str, text: &'a str) -> &'a str {
    if secret.is_empty() {
        option(text, "rpc-secret").unwrap_or_default()
    } else {
        secret
    }
}
fn managed() -> Vec<(&'static str, String)> {
    vec![
        ("on-download-start", "/aria2/scripts/start.sh".into()),
        ("on-download-stop", "/aria2/scripts/stop.sh".into()),
        ("on-download-complete", "/aria2/scripts/completed.sh".into()),
        ("on-download-pause", "/aria2/scripts/pause.sh".into()),
        ("rpc-listen-port", var("PORT", "6800")),
        ("dht-listen-port", var("BTPORT", "32516")),
        ("listen-port", var("BTPORT", "32516")),
        (
            "bt-save-metadata",
            (var("SMD", "true") == "true").to_string(),
        ),
        ("file-allocation", allocation()),
    ]
}
/// 仅替换受管键，保留用户的其他选项、注释和行尾。
fn patch(text: &str, options: &[(&str, String)]) -> io::Result<String> {
    let mut out = String::new();
    let mut written = vec![false; options.len()];
    for line in text.split_inclusive('\n') {
        let key = line.split_once('=').map_or(line, |(k, _)| k).trim();
        if let Some((idx, (name, value))) = options
            .iter()
            .enumerate()
            .find(|(_, (k, v))| *k == key && !v.is_empty())
        {
            if !written[idx] {
                out.push_str(&format!("{name}={value}\n"));
                written[idx] = true;
            }
        } else {
            out.push_str(line);
        }
    }
    for (idx, (name, value)) in options.iter().enumerate() {
        if value.contains(['\n', '\r']) {
            return Err(io::Error::other("选项含换行符"));
        }
        if !written[idx] && !value.is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&format!("{name}={value}\n"));
        }
    }
    Ok(out)
}
pub fn write_conf(path: &Path, options: &[(&str, String)]) -> io::Result<()> {
    let text = fs::read_to_string(path)?;
    let result = patch(&text, options)?;
    if result != text {
        crate::config::replace(path, &result)?;
    }
    if options.iter().any(|(key, _)| *key == "bt-tracker") {
        log!(
            INFO,
            "Tracker",
            "✓ 已同步 {} 中的 bt-tracker",
            path.display()
        );
    }
    Ok(())
}

pub fn restart_hours() -> Option<u8> {
    parse_restart_hours(&var("CRA2B", "false"))
}
fn parse_restart_hours(raw: &str) -> Option<u8> {
    if raw == "false" {
        return None;
    }
    let digits = raw.chars().filter(char::is_ascii_digit).collect::<String>();
    Some(if digits.starts_with('0') {
        2
    } else {
        digits
            .parse()
            .ok()
            .filter(|h| (1..=24).contains(h))
            .unwrap_or(2)
    })
}
pub fn has_a2b() -> bool {
    Path::new("/usr/local/bin/aria2b").is_file()
}
fn checked(cmd: &mut Command) -> io::Result<()> {
    if cmd.status()?.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{:?} 执行失败",
            cmd.get_program()
        )))
    }
}
pub fn configure() -> io::Result<()> {
    let mut options = managed();
    if var("UT", "true") == "true" {
        match tracker::fetch() {
            Ok(list) => options.push(("bt-tracker", list)),
            Err(e) => log!(ERROR, "Tracker", "{e}"),
        }
    }
    write_conf(Path::new(CONF), &options)?;
    let mut cron = fs::read_to_string("/aria2/conf/rpc-tracker0")?;
    if !cron.ends_with('\n') {
        cron.push('\n');
    }
    if var("RUT", "true") == "true" {
        cron.push_str("0 5 * * * /usr/local/bin/aria2-helper tracker rpc\n");
    }
    if has_a2b()
        && var("A2B", "false") == "true"
        && let Some(hours) = restart_hours()
    {
        log!(INFO, "Aria2B", "计划每 {hours} 小时重启服务");
        cron.push_str(&format!(
            "0 */{hours} * * * s6-svc -r /var/run/s6/services/aria2b # restart-aria2b\n"
        ));
    }
    fs::write("/etc/crontabs/root", cron)?;
    checked(&mut Command::new("/usr/sbin/crond"))
}
pub fn permissions() -> io::Result<()> {
    checked(Command::new("chown").args(["-R", "abc:abc", "/config", "/www", "/downloads"]))
}

fn aria2b_command(text: &str, secret: &str) -> Command {
    let mut cmd = Command::new("aria2b");
    // v3.0.0 不识别 rpc-secure 的省略值写法，仍由 helper 指定本地 RPC 地址。
    cmd.args(["-c", CONF, "-u", &rpc::address(secure(text))]);
    // 密钥不进入命令行。SECRET 为空时让 aria2b 和 aria2c 一起读取配置文件。
    cmd.env_remove("SECRET").env_remove("ARIA2B_RPC_SECRET");
    if !secret.is_empty() {
        cmd.env("ARIA2B_RPC_SECRET", secret);
    }
    if var("A2B_DISABLE_LOG", "false") == "true" {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    cmd
}

/// exec 保留 s6 直接监管的服务 PID，关闭可选服务时让 s6 保持 down。
pub fn service(name: &str) -> io::Result<()> {
    let secret = var("SECRET", "");
    let mut cmd = match name {
        "aria2" => {
            let mut cmd = Command::new("s6-setuidgid");
            // 与暂停 worker 共用按 GID 加锁的路径，只对本镜像的核心启用。
            cmd.env("ARIA2_PAUSE_LOCK_PREFIX", crate::events::PAUSE_LOCK_PREFIX)
                .args(["abc", "aria2c", "--conf-path=/config/aria2.conf"])
                .arg(format!("--disk-cache={}", var("CACHE", "128M")))
                .arg(format!("--quiet={}", var("QUIET", "true")));
            if !secret.is_empty() {
                cmd.arg(format!("--rpc-secret={secret}"));
            }
            if let Some(arg) = history_default_arg(&fs::read_to_string(CONF)?) {
                cmd.arg(arg);
            }
            if let Ok(value) = env::var("BT_MIN_FILE_SIZE") {
                cmd.arg(format!("--bt-min-file-size={}", bt_min_file_size(&value)?));
            }
            for (k, flag) in [
                ("BT_TRACKER_PROXY", "bt-tracker-proxy"),
                ("BT_TRACKER_PROXY_REMOTE_DNS", "bt-tracker-proxy-remote-dns"),
                ("BT_TRACKER_PROXY_UDP", "bt-tracker-proxy-udp"),
            ] {
                if let Ok(v) = env::var(k)
                    && (k == "BT_TRACKER_PROXY" || !v.is_empty())
                {
                    cmd.arg(format!("--{flag}={v}"));
                }
            }
            cmd
        }
        "webui" if var("WEBUI", "true") == "true" => {
            let port = var("WEBUI_PORT", "8080");
            log!(INFO, "WebUI", "正在启动 AriaNg，监听端口 {port}");
            let mut cmd = Command::new("darkhttpd");
            cmd.args([
                "/www",
                "--index",
                "index.html",
                "--header",
                "Cache-Control: no-cache",
                "--log",
                "/dev/null",
                "--port",
                &port,
            ]);
            cmd
        }
        "aria2b" if var("A2B", "false") == "true" => {
            let text = fs::read_to_string(CONF)?;
            log!(INFO, "Aria2B", "正在启动 aria2b，RPC 未就绪时将自动重试");
            aria2b_command(&text, &secret)
        }
        "webui" | "aria2b" => {
            let service = if name == "webui" { "WebUI" } else { "Aria2B" };
            log!(
                INFO,
                service,
                "服务已禁用（{}）",
                if name == "webui" {
                    "WEBUI 未启用"
                } else {
                    "A2B 未启用"
                }
            );
            let mut cmd = Command::new("s6-svc");
            cmd.args(["-d", "."]);
            cmd
        }
        _ => return Err(io::Error::other("未知服务")),
    };
    Err(cmd.exec())
}

#[test]
fn options() {
    assert!(!secure("#rpc-secure=true\nrpc-secure=false"));
    assert!(secure(" rpc-secure = true # local"));
    assert!(!secure("#rpc-secure"));
    assert!(secure("rpc-secure=false\n rpc-secure \r\n"));
    assert!(secure("rpc-secure= \r\n"));
    assert!(!secure("rpc-secure\nrpc-secure=false"));
    assert_eq!(option("x=false\n x = true\r\n", "x"), Some("true"));
    let input = "# old\r\nother=yes\nx=2\nx=1\n#x=1";
    let out = patch(
        input,
        &[
            ("x", "3".into()),
            ("bt-tracker", "udp://test?a=b&c=d".into()),
        ],
    )
    .unwrap();
    assert_eq!(
        out,
        "# old\r\nother=yes\nx=3\n#x=1\nbt-tracker=udp://test?a=b&c=d\n"
    );
    assert_eq!(parse_restart_hours("false"), None);
    assert_eq!(parse_restart_hours("2h"), Some(2));
    assert_eq!(parse_restart_hours("12h"), Some(12));
    assert_eq!(parse_restart_hours("33h"), Some(2));
}

#[test]
fn rpc_secret_follows_aria2_overrides() {
    let conf = "rpc-secret=old\r\n rpc-secret = a=b#c \r\n#rpc-secret=ignored";
    assert_eq!(rpc_secret("", conf), "a=b#c");
    assert_eq!(rpc_secret("override", conf), "override");
    assert_eq!(rpc_secret("", "#rpc-secret=ignored"), "");
}

#[test]
fn bt_min_file_size_uses_uppercase_mb() {
    assert_eq!(bt_min_file_size("100MB").unwrap(), "100MB");
    for value in ["0", "0MB", "000MB"] {
        assert_eq!(bt_min_file_size(value).unwrap(), "0");
    }
    for value in ["", "1", "MB", "-1MB", "1.5MB", "1M", "1mb", "1KB", "1MB\n"] {
        assert!(bt_min_file_size(value).is_err());
    }
}

#[test]
fn aria2b_keeps_secrets_out_of_arguments() {
    use std::ffi::OsStr;

    for secret in ["--flush", "00=a#b", ""] {
        let cmd = aria2b_command("rpc-secret=stored\r\nrpc-secure\r\n", secret);
        assert!(cmd.get_args().eq(["-c", CONF, "-u", &rpc::address(true)]));
        let expected = (!secret.is_empty()).then_some(OsStr::new(secret));
        assert!(cmd.get_envs().any(|(k, v)| k == "SECRET" && v.is_none()));
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "ARIA2B_RPC_SECRET" && v == expected)
        );
    }
}
