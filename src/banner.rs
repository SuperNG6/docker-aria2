use crate::{
    config::Settings,
    init::{allocation, has_a2b, option, restart_hours, secure},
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
fn boolean(value: &str) -> &'static str {
    match value {
        "true" => "[启用]",
        "false" => "[禁用]",
        _ => "[配置异常]",
    }
}
fn read(path: &str) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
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
    let token = var("SECRET", "");
    let proxy = env::var("BT_TRACKER_PROXY").unwrap_or_else(|_| {
        option(&text, "bt-tracker-proxy")
            .unwrap_or_default()
            .to_owned()
    });
    let immediate = matches!(
        option(&text, "bt-remove-unselected-file-immediately"),
        Some("" | "true")
    );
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
    row("时区设置", var("TZ", "Asia/Shanghai"));

    section("🌐 服务配置");
    row("RPC端口", var("PORT", "6800"));
    row("RPC协议", if secure(&text) { "HTTPS" } else { "HTTP" });
    state(
        "RPC鉴权",
        match token.as_str() {
            "" => "[未启用，警告]",
            "yourtoken" => "[默认令牌，危险]",
            _ => "[已配置]",
        },
    );
    row(
        "WebUI端口",
        format_args!("{} {}", var("WEBUI_PORT", "8080"), flag("WEBUI")),
    );
    row(
        "BT/DHT端口",
        format_args!("{} (TCP/UDP)", var("BTPORT", "32516")),
    );
    row(
        "用户权限",
        format_args!(
            "PUID={}, PGID={}",
            capture("id", &["-u", "abc"]),
            capture("id", &["-g", "abc"])
        ),
    );

    section("⚙️  下载核心");
    row("磁盘缓存", var("CACHE", "128M"));
    row("文件预分配", allocation());
    state("静默模式", flag("QUIET"));
    state("保存磁力为种子", flag("SMD"));
    state("BT 取消选择即时清理", enabled(immediate));
    state("Tracker SOCKS5", enabled(!proxy.is_empty()));

    if !conf.exists() || !settings.exists() {
        section("📝 配置状态");
        row("首次配置", "检测到配置文件缺失，本次将创建默认配置");
        row("Aria2 配置", conf.display());
        row("任务管理配置", settings.display());
        row("文件过滤规则", "/config/文件过滤.conf");
    }
    section("🔄 Tracker 更新");
    state("启动更新Tracker", flag("UT"));
    state(
        "定时更新Tracker",
        if var("RUT", "true") == "true" {
            "[启用，每日05:00]"
        } else {
            "[禁用]"
        },
    );
    state(
        "自定义Tracker源",
        if var("CTU", "").is_empty() {
            "[未配置]"
        } else {
            "[已配置]"
        },
    );

    section("📂 任务管理");
    if settings.exists() {
        let [remove, movement, filter, empty, torrent, repeat, pause] =
            Settings::load(settings)?.fields();
        state(
            "完成任务自动移动",
            if movement == "dmof" {
                "[按规则启用：根目录单文件不移动]"
            } else {
                boolean(&movement)
            },
        );
        state("暂停任务移动", boolean(&pause));
        if movement == "true" || movement == "dmof" || pause == "true" {
            row("完成目录", "/downloads/completed");
        }
        row(
            "停止任务处理",
            match remove.as_str() {
                "rmaria" => "仅清理 .aria2",
                "delete" => "\x1b[1;31m永久删除文件\x1b[0m",
                "recycle" => "移动到回收站 /downloads/recycle",
                _ => "[配置异常]",
            },
        );
        state("重复任务拦截", boolean(&repeat));
        let mode = match torrent.as_str() {
            "retain" => "保留",
            "rename" => "重命名",
            "delete" => "删除",
            "backup" => "备份",
            "backup-rename" => "重命名并备份",
            _ => "[配置异常]",
        };
        let note = if var("SMD", "true") == "true" {
            ""
        } else {
            " [不生效：磁力元数据保存未启用]"
        };
        row("磁力种子处理", format_args!("{mode}{note}"));
        state("下载完成文件过滤", boolean(&filter));
        state(
            "过滤后删除空目录",
            if filter != "true" && empty == "true" {
                "[不生效：文件过滤未启用]"
            } else {
                boolean(&empty)
            },
        );
    } else {
        row("附加下载处理", "本次使用项目默认配置");
    }

    section("🛡️  客户端管理");
    if has {
        let active = var("A2B", "false") == "true";
        state("屏蔽吸血客户端", enabled(active));
        if active {
            row(
                "Aria2B定时重启",
                restart_hours(&var("CRA2B", "2h"))
                    .map(|h| format!("每{h}小时"))
                    .unwrap_or_else(|| "[禁用]".into()),
            );
            state(
                "Aria2B运行日志",
                enabled(var("A2B_DISABLE_LOG", "false") != "true"),
            );
        } else {
            for label in ["Aria2B定时重启", "Aria2B运行日志"] {
                state(label, "[不生效：Aria2B 未启用]");
            }
        }
    } else {
        state("屏蔽吸血客户端", "[不可用：standard 镜像未安装]");
    }

    section("📚 帮助链接");
    row("项目地址", "https://github.com/SuperNG6/docker-aria2");
    row(
        "使用教程",
        "https://sleele.com/2019/09/27/docker-aria2的最佳实践",
    );
    row("Docker Hub", "https://hub.docker.com/r/superng6/aria2");
    println!("\n{RULE}\n     \x1b[1;32m✓ 启动配置检查完成\x1b[0m\n{RULE}\n");
    let warning = match token.as_str() {
        "yourtoken" => "正在使用公开的默认 RPC 令牌",
        "" => "RPC 身份验证未启用",
        _ => return Ok(()),
    };
    eprintln!(
        "\x1b[1;31m ⚠ 安全警告 · {warning}\x1b[0m\n\n     \x1b[1;33m任何能访问 RPC 端口的人都可能控制你的 Aria2。\n     请生成随机令牌并设置环境变量后重建容器。\x1b[0m\n\n         openssl rand -hex 24\n         -e SECRET=<random_string>\n\n{RULE}"
    );
    Ok(())
}
