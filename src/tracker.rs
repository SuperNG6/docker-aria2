use crate::{rpc, var};
use serde_json::json;
use std::{collections::BTreeSet, io, process::Command};

const PRIMARY: &str =
    "https://cdn.jsdelivr.net/gh/XIU2/TrackersListCollection@master/all_aria2.txt";
const MIRROR: &str = "https://cf.trackerslist.com/all_aria2.txt";

fn parse(input: &str) -> Option<Vec<String>> {
    let mut result = Vec::new();
    for line in input
        .split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        let (scheme, address) = line.split_once("://")?;
        if !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            || !scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
            || address.is_empty()
            || line.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return None;
        }
        result.push(line.to_owned());
    }
    (!result.is_empty()).then_some(result)
}

/// curl 即便输出了合法的部分数据，只要退出码非零就丢弃整份响应。
fn download(url: &str) -> Option<Vec<String>> {
    (0..2).find_map(|_| {
        let out = Command::new("curl")
            .args([
                "-fsSL",
                "--connect-timeout",
                "3",
                "--max-time",
                "3",
                "--",
                url,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        parse(std::str::from_utf8(&out.stdout).ok()?)
    })
}
fn collect(custom: &str, mut get: impl FnMut(&str) -> Option<Vec<String>>) -> Option<String> {
    if custom.is_empty() {
        return get(PRIMARY)
            .or_else(|| {
                log!(
                    WARNING,
                    "Tracker",
                    "jsDelivr 不可用，尝试 cf.trackerslist.com"
                );
                get(MIRROR)
            })
            .map(|v| v.join(","));
    }
    let values = custom
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .enumerate()
        .filter_map(|(i, url)| {
            get(url).or_else(|| {
                log!(
                    WARNING,
                    "Tracker",
                    "CTU 自定义来源第 {} 项获取失败或列表无效，已跳过",
                    i + 1
                );
                None
            })
        })
        .flatten()
        .collect::<BTreeSet<_>>();
    (!values.is_empty()).then(|| values.into_iter().collect::<Vec<_>>().join(","))
}
pub fn fetch() -> io::Result<String> {
    let custom = var("CTU", "");
    let source = if custom.is_empty() {
        "内置公共源"
    } else {
        "自定义来源"
    };
    log!(INFO, "Tracker", "正在获取 Tracker 列表 · {source}");
    collect(&custom, download)
        .inspect(|list| {
            log!(
                INFO,
                "Tracker",
                "✓ 获取成功，共 {} 条",
                list.split(',').count()
            )
        })
        .ok_or_else(|| io::Error::other("无法获取 Tracker 列表，保留原 bt-tracker"))
}
pub fn update_rpc() -> io::Result<()> {
    let list = fetch()?;
    if rpc::call("aria2.changeGlobalOption", &[json!({"bt-tracker":list})])? != "OK" {
        return Err(io::Error::other("Tracker RPC 接口错误"));
    }
    log!(INFO, "Tracker", "✓ 已通过 RPC 更新 bt-tracker");
    Ok(())
}

#[test]
fn sources() {
    assert!(parse("udp://a\n<html>").is_none());
    assert!(parse(" # ignored\n").is_none());
    assert_eq!(
        collect("", |url| if url == PRIMARY {
            None
        } else {
            parse("udp://b\r\nudp://a")
        })
        .as_deref(),
        Some("udp://b,udp://a")
    );
    assert_eq!(
        collect("", |url| {
            assert_eq!(url, PRIMARY);
            parse("udp://a")
        })
        .as_deref(),
        Some("udp://a")
    );
    assert_eq!(
        collect(" a, b, c ", |url| match url {
            "a" => parse("udp://b,udp://a"),
            "b" => parse("udp://b"),
            _ => None,
        })
        .as_deref(),
        Some("udp://a,udp://b")
    );
}
