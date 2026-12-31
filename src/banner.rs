use crate::{
    config::Settings,
    init::{allocation, bt_min_file_size, has_a2b, option, restart_hours, rpc_secret, secure},
    var,
};
use serde_json::Value;
use std::{env, fs, io, path::Path, process::Command};

fn enabled(value: bool) -> &'static str {
    if value { "[启用]" } else { "[禁用]" }
}
fn flag(k: &str) -> &'static str {
    enabled(var(k, "true") == "true")
}
fn read(path: &str) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn identity(option: &str, key: &str) -> String {
    let id = capture("id", &[option, "abc"]);
    if id.is_empty() {
        var(key, "未知")
    } else {
        id
    }
}
fn capture(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|r| r.status.success())
        .map(|r| String::from_utf8_lossy(&r.stdout).trim().to_string())
        .unwrap_or_default()
}

const RULE: &str = "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━";

fn section(title: &str) {
    println!(
        "\n \x1b[1;36m{title}\x1b[0m\n \x1b[90m{}\x1b[0m",
        "─".repeat(65)
    );
}

// 标签仅有中文和 ASCII。右对齐标签，避免长路径或不同宽度的图标挤歪右边框。
fn row(label: &str, value: impl std::fmt::Display) {
    let width: usize = label
        .chars()
        .map(|c| if c.is_ascii() { 1 } else { 2 })
        .sum();
    println!(
        "{:pad$}{label}: {value}",
        "",
        pad = 24usize.saturating_sub(width)
    );
}

fn state(label: &str, value: &str) {
    let (color, symbol) = if value.starts_with("[禁用") || value == "[未配置]" {
        (90, "○")
    } else if value.starts_with("[不") {
        (90, "─")
    } else if value.contains("警告") || value.contains("危险") || value.contains("异常") {
        (33, "⚠")
    } else {
        (32, "●")
    };
    row(
        label,
        format_args!("{value}  \x1b[1;{color}m{symbol}\x1b[0m"),
    );
}

pub fn print(conf: &Path, settings: &Path) -> io::Result<()> {
    let text = if conf.exists() {
        fs::read_to_string(conf)?
    } else {
        fs::read_to_string("/aria2/conf/aria2.conf.default")?
    };
    let versions = read("/aria2/build-date");
    let version = |prefix: &str| {
        versions
            .lines()
            .find_map(|l| l.strip_prefix(prefix))
            .unwrap_or("未知")
    };
    let meta: Value = serde_json::from_str(&read("/aria2/build-info.json")).unwrap_or_default();
    let core = capture("aria2c", &["--version"]);
    let secret = var("SECRET", "");
    let token = rpc_secret(&secret, &text);
    let proxy = env::var("BT_TRACKER_PROXY").unwrap_or_else(|_| {
        option(&text, "bt-tracker-proxy")
            .unwrap_or_default()
            .to_owned()
    });
    let immediate = matches!(
        option(&text, "bt-remove-unselected-file-immediately"),
        Some("" | "true")
    );
    let size = env::var("BT_MIN_FILE_SIZE").ok();
    let threshold = bt_min_file_size(
        size.as_deref()
            .or_else(|| option(&text, "bt-min-file-size"))
            .unwrap_or("0"),
    )?;
    let has = has_a2b();
    let arch = match env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "arm/v7",
        v => v,
    };
    println!(
        "\n\x1b[1;36m{RULE}\n\n     ▄▀█ █▀█ █ ▄▀█ ▀▀█\n     █▀█ █▀▄ █ █▀█ █▄▄    Docker Aria2 · SuperNG6\n\n{RULE}\x1b[0m"
    );
    section("📦 镜像信息");
    row(
        "镜像版本",
        format_args!("docker-aria2-{}", version("docker-aria2-")),
    );
    row("镜像变体", if has { "a2b" } else { "standard" });
    row("平台架构", format_args!("linux/{arch}"));
    row(
        "系统版本",
        format_args!("Alpine Linux {}", read("/etc/alpine-release")),
    );
    row(
        "Aria2版本",
        core.lines()
            .next()
            .and_then(|l| l.split_whitespace().last())
            .unwrap_or("未知"),
    );
    row(
        "SuperNG6 核心",
        format_args!(
            "{} ({} · {:.8})",
            read("/aria2/core.version"),
            meta["target"].as_str().unwrap_or("未知"),
            meta["commit"].as_str().unwrap_or("未知")
        ),
    );
    row(
        "AriaNg版本",
        version("docker-ariang-").trim_start_matches('v'),
    );
    if has {
        row("Aria2B版本", version("docker-aria2b-"));
    }
    row("时区设置 (TZ)", var("TZ", "Asia/Shanghai"));

    section("🌐 服务配置");
    row("RPC端口 (PORT)", var("PORT", "6800"));
    row("RPC协议", if secure(&text) { "HTTPS" } else { "HTTP" });
    state(
        if secret.is_empty() && !token.is_empty() {
            "RPC鉴权 (rpc-secret)"
        } else {
            "RPC鉴权 (SECRET)"
        },
        match token {
            "" => "[未启用，警告]",
            "yourtoken" => "[默认令牌，危险]",
            _ => "[已配置]",
        },
    );
    row(
        "WebUI",
        format_args!(
            "WEBUI_PORT={} · WEBUI={}",
            var("WEBUI_PORT", "8080"),
            var("WEBUI", "true") == "true"
        ),
    );
    row(
        "BT/DHT (BTPORT)",
        format_args!("{} (TCP/UDP)", var("BTPORT", "32516")),
    );
    row(
        "用户权限",
        format_args!(
            "PUID={}, PGID={}",
            identity("-u", "PUID"),
            identity("-g", "PGID")
        ),
    );

    section("⚙️  下载核心");
    row("磁盘缓存 (CACHE)", var("CACHE", "128M"));
    row("文件预分配 (FA)", allocation());
    state("静默模式 (QUIET)", flag("QUIET"));
    state("保存 .torrent (SMD)", flag("SMD"));
    row(
        "BT 小文件过滤默认值",
        format_args!(
            "bt-min-file-size={threshold}{}",
            if threshold == "0" { " [关闭]" } else { "" }
        ),
    );
    row(
        "BT 取消选择即时清理",
        format_args!("bt-remove-unselected-file-immediately={immediate}"),
    );
    state("bt-tracker-proxy", enabled(!proxy.is_empty()));

    if !conf.exists() || !settings.exists() {
        section("📝 配置状态");
        row("首次配置", "检测到配置文件缺失，本次将创建默认配置");
        row("Aria2 配置", conf.display());
        row("任务管理配置", settings.display());
        row("文件过滤规则", "/config/文件过滤.conf");
    }
    section("🔄 Tracker 更新");
    state("启动更新 (UT)", flag("UT"));
    state(
        "定时更新 (RUT)",
        if var("RUT", "true") == "true" {
            "[启用，每日05:00]"
        } else {
            "[禁用]"
        },
    );
    state(
        "自定义来源 (CTU)",
        if var("CTU", "").is_empty() {
            "[未配置]"
        } else {
            "[已配置]"
        },
    );

    section("📂 任务管理 · setting.conf");
    let mut invalid = false;
    if settings.exists() {
        let options = Settings::load(settings)?;
        let save = var("SMD", "true") == "true";
        for (key, value, original) in options.entries() {
            if let Some(raw) = original {
                invalid = true;
                // 只展示简单拼写错误，不回显地址、控制符和 RPC 密钥。
                let visible = raw.len() <= 32
                    && raw
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                    && (token.is_empty() || !raw.contains(token));
                let shown = if visible { raw } else { "已隐藏" };
                println!("  \x1b[1;33m⚠ {key}={shown}  [配置异常，按 {key}={value} 处理]\x1b[0m");
            }
            let note = match (key, value) {
                ("remove-task", "rmaria") => "仅清理 .aria2",
                ("remove-task", "recycle") => "移至 /downloads/recycle",
                ("remove-task", "delete") => "\x1b[1;31m永久删除文件\x1b[0m",
                ("move-task", "dmof") => "移至 /downloads/completed，跳过根目录单文件",
                ("move-task", "true") => "完成后移至 /downloads/completed",
                ("move-task", "false") => "完成后不移动",
                ("move-paused-task", "true") => "暂停 30 秒后移至 /downloads/completed",
                ("move-paused-task", "false") => "暂停后不移动",
                ("remove-repeat-task", "true") => "拦截重复任务",
                ("remove-repeat-task", "false") => "不拦截重复任务",
                ("content-filter", "true") => "按 /config/文件过滤.conf 过滤",
                ("content-filter", "false") => "不执行文件过滤",
                ("delete-empty-dir", "true") if !options.filter() => {
                    "清理空目录 [不生效：content-filter 未启用]"
                }
                ("delete-empty-dir", "true") => "过滤后清理空目录",
                ("delete-empty-dir", "false") => "保留空目录",
                ("handle-torrent", "retain") => "保留 .torrent",
                ("handle-torrent", "delete") => "删除 .torrent",
                ("handle-torrent", "rename") => "重命名 .torrent",
                ("handle-torrent", "backup") => "备份至 /config/backup-torrent",
                ("handle-torrent", "backup-rename") => "重命名并备份至 /config/backup-torrent",
                _ => return Err(io::Error::other(format!("缺少 {key} 的配置说明"))),
            };
            let mark = if key == "delete-empty-dir" && value == "true" && !options.filter() {
                "\x1b[90m─"
            } else if value == "false" {
                "\x1b[90m○"
            } else {
                "\x1b[1;32m●"
            };
            let suffix = if key == "handle-torrent" && !save {
                " [SMD=false，仍处理已有的元数据种子]"
            } else {
                ""
            };
            println!(
                "  {mark}\x1b[0m {:<29} {note}{suffix}",
                format!("{key}={value}")
            );
        }
    } else {
        row("附加下载处理", "本次使用项目默认配置");
    }

    section("🛡️  客户端管理");
    if has {
        let active = var("A2B", "false") == "true";
        state("屏蔽吸血客户端 (A2B)", enabled(active));
        if active {
            row(
                "定时重启 (CRA2B)",
                restart_hours()
                    .map(|h| format!("每{h}小时"))
                    .unwrap_or_else(|| "[禁用]".into()),
            );
            row(
                "A2B_DISABLE_LOG",
                if var("A2B_DISABLE_LOG", "false") == "true" {
                    "true · 不输出日志"
                } else {
                    "false · 输出日志"
                },
            );
        } else {
            for label in ["定时重启 (CRA2B)", "A2B_DISABLE_LOG"] {
                state(label, "[不生效：A2B=false]");
            }
        }
    } else {
        state("屏蔽吸血客户端 (A2B)", "[不可用：standard 镜像未安装]");
    }

    section("📚 帮助链接");
    row("项目地址", "https://github.com/SuperNG6/docker-aria2");
    row(
        "使用教程",
        "https://sleele.com/2019/09/27/docker-aria2的最佳实践",
    );
    row("Docker Hub", "https://hub.docker.com/r/superng6/aria2");
    if invalid {
        println!(
            "\n{RULE}\n     \x1b[1;33m⚠ 任务配置存在异常，请检查 {}\x1b[0m\n{RULE}\n",
            settings.display()
        );
    } else {
        println!("\n{RULE}\n     \x1b[1;32m✓ 启动配置检查完成\x1b[0m\n{RULE}\n");
    }
    let warning = match token {
        "yourtoken" => "正在使用公开的默认 RPC 令牌",
        "" => "RPC 身份验证未启用",
        _ => return Ok(()),
    };
    eprintln!(
        "\x1b[1;31m ⚠ 安全警告 · {warning}\x1b[0m\n\n     \x1b[1;33m任何能访问 RPC 端口的人都可能控制你的 Aria2。\n     请生成随机令牌并设置环境变量后重建容器。\x1b[0m\n\n         openssl rand -hex 24\n         -e SECRET=<random_string>\n\n{RULE}"
    );
    Ok(())
}
