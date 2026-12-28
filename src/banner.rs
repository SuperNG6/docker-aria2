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
    println!("================ Docker-Aria2 容器启动信息 ================");
    println!(
        "镜像版本: docker-aria2-{}\n镜像变体: {}\nAriaNg版本: {}\nAria2版本: {}",
        version("docker-aria2-"),
        if has { "a2b" } else { "standard" },
        version("docker-ariang-").trim_start_matches('v'),
        core.lines()
            .next()
            .and_then(|l| l.split_whitespace().last())
            .unwrap_or("未知")
    );
    if has {
        println!("Aria2B版本: {}", version("docker-aria2b-"));
    }
    println!(
        "平台架构: {arch}\n系统版本: Alpine Linux {}\n时区设置: {}",
        read("/etc/alpine-release"),
        var("TZ", "Asia/Shanghai")
    );
    println!(
        "RPC端口: {}\nRPC协议: {}\nRPC鉴权: {}",
        var("PORT", "6800"),
        if secure(&text) { "HTTPS" } else { "HTTP" },
        match token.as_str() {
            "" => "[未启用，警告]",
            "yourtoken" => "[默认令牌，危险]",
            _ => "[已配置]",
        }
    );
    println!(
        "WebUI端口: {} {}\nBT/DHT端口: {} (TCP/UDP)",
        var("WEBUI_PORT", "8080"),
        flag("WEBUI"),
        var("BTPORT", "32516")
    );
    println!(
        "磁盘缓存: {}\n文件预分配: {}\n静默模式: {}\n用户权限: PUID={}, PGID={}",
        var("CACHE", "128M"),
        allocation(),
        flag("QUIET"),
        capture("id", &["-u", "abc"]),
        capture("id", &["-g", "abc"])
    );
    if !conf.exists() || !settings.exists() {
        println!("首次配置: 检测到配置文件缺失，本次将创建默认配置");
    }
    println!(
        "启动更新Tracker: {}\n定时更新Tracker: {}\n自定义Tracker源: {}\n保存磁力为种子: {}",
        flag("UT"),
        if var("RUT", "true") == "true" {
            "[启用，每日05:00]"
        } else {
            "[禁用]"
        },
        if var("CTU", "").is_empty() {
            "[未配置]"
        } else {
            "[已配置]"
        },
        flag("SMD")
    );
    if settings.exists() {
        let [remove, movement, filter, empty, torrent, repeat, pause] =
            Settings::load(settings)?.fields();
        println!(
            "完成任务自动移动: {}",
            if movement == "dmof" {
                "[按规则启用：根目录单文件不移动]"
            } else {
                boolean(&movement)
            }
        );
        println!(
            "停止任务处理: {}",
            match remove.as_str() {
                "rmaria" => "仅清理 .aria2",
                "delete" => "永久删除文件",
                "recycle" => "移动到回收站",
                _ => "[配置异常]",
            }
        );
        println!(
            "下载完成文件过滤: {}\n过滤后删除空目录: {}",
            boolean(&filter),
            if filter != "true" && empty == "true" {
                "[不生效：文件过滤未启用]"
            } else {
                boolean(&empty)
            }
        );
        println!(
            "磁力种子处理: {}{}",
            match torrent.as_str() {
                "retain" => "保留",
                "rename" => "重命名",
                "delete" => "删除",
                "backup" => "备份",
                "backup-rename" => "重命名并备份",
                _ => "[配置异常]",
            },
            if var("SMD", "true") == "true" {
                ""
            } else {
                " [不生效：磁力元数据保存未启用]"
            }
        );
        println!(
            "重复任务拦截: {}\n暂停任务移动: {}",
            boolean(&repeat),
            boolean(&pause)
        );
    } else {
        println!("附加下载处理: 本次使用项目默认配置");
    }
    println!(
        "SuperNG6 核心: {} ({} · {:.8})",
        read("/aria2/core.version"),
        meta["target"].as_str().unwrap_or("未知"),
        meta["commit"].as_str().unwrap_or("未知")
    );
    println!(
        "BT 取消选择即时清理: {}\nTracker SOCKS5: {}",
        enabled(immediate),
        enabled(!proxy.is_empty())
    );
    if has {
        let active = var("A2B", "false") == "true";
        println!("屏蔽吸血客户端: {}", enabled(active));
        if active {
            println!(
                "Aria2B定时重启: {}\nAria2B运行日志: {}",
                restart_hours(&var("CRA2B", "2h"))
                    .map(|h| format!("每{h}小时"))
                    .unwrap_or_else(|| "[禁用]".into()),
                enabled(var("A2B_DISABLE_LOG", "false") != "true")
            );
        } else {
            println!(
                "Aria2B定时重启: [不生效：Aria2B 未启用]\nAria2B运行日志: [不生效：Aria2B 未启用]"
            );
        }
    } else {
        println!("屏蔽吸血客户端: [不可用：standard 镜像未安装]");
    }
    println!(
        "项目地址: https://github.com/SuperNG6/docker-aria2\n使用教程: https://sleele.com/2019/09/27/docker-aria2的最佳实践\nDocker Hub: https://hub.docker.com/r/superng6/aria2\n启动配置检查完成"
    );
    if token.is_empty() || token == "yourtoken" {
        eprintln!(
            "警告：当前使用公开默认令牌或未配置 SECRET，任何可访问 RPC 的人都能控制 aria2。请执行 openssl rand -hex 24 生成随机令牌并更新 SECRET。"
        );
    }
    Ok(())
}
