//! curl 负责传输，Rust 负责 JSON-RPC 契约，凭据经 stdin 发送。
use crate::{init, var};
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    process::{Command, Stdio},
};

pub fn address(secure: bool) -> String {
    format!(
        "{}://127.0.0.1:{}/jsonrpc",
        if secure { "https" } else { "http" },
        var("PORT", "6800")
    )
}
fn payload(method: &str, params: &[Value], secret: &str) -> Value {
    let mut all = Vec::new();
    if !secret.is_empty() {
        all.push(json!(format!("token:{secret}")));
    }
    all.extend_from_slice(params);
    json!({"jsonrpc":"2.0","id":"NG6","method":method,"params":all})
}
fn decode(data: &[u8]) -> io::Result<Value> {
    let mut reply: Value = serde_json::from_slice(data)?;
    if reply.get("error").is_some() || reply["result"].is_null() {
        return Err(io::Error::other("RPC 调用被拒绝或缺少结果"));
    }
    Ok(reply["result"].take())
}
fn request(url: &str, body: &[u8]) -> io::Result<Value> {
    let mut cmd = Command::new("curl");
    if url.starts_with("https:") {
        cmd.arg("-k");
    }
    let mut child = cmd
        .args([
            "-fs",
            "--noproxy",
            "*",
            "--connect-timeout",
            "5",
            "--max-time",
            "15",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let write = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("无法发送 RPC 请求"))?
        .write_all(body);
    let out = child.wait_with_output()?;
    write?;
    if !out.status.success() {
        return Err(io::Error::other("无法连接本地 RPC"));
    }
    decode(&out.stdout)
}
pub fn call(method: &str, params: &[Value]) -> io::Result<Value> {
    let secret = var("SECRET", "");
    let text = if secret.is_empty() {
        std::fs::read_to_string(init::CONF)?
    } else {
        String::new()
    };
    let body = serde_json::to_vec(&payload(method, params, init::rpc_secret(&secret, &text)))?;
    request(&address(false), &body).or_else(|_| request(&address(true), &body))
}
pub fn status(gid: &str) -> io::Result<Value> {
    let reply = call(
        "aria2.tellStatus",
        &[json!(gid), json!(["dir", "status", "infoHash", "pauseId"])],
    )?;
    if reply["status"].as_str().is_none_or(str::is_empty)
        || reply["dir"].as_str().is_none_or(str::is_empty)
    {
        return Err(io::Error::other("任务状态或下载目录缺失"));
    }
    Ok(reply)
}

// 只能归档本次暂停。旧核心或历史库不可用时不能用 remove 代替。
pub fn archive_paused(gid: &str, pause_id: &str) -> io::Result<()> {
    let reply = call(
        "aria2.archivePausedDownload",
        &[json!(gid), json!(pause_id)],
    )?;
    if reply.as_str() != Some(gid) {
        return Err(io::Error::other("归档响应与任务不符"));
    }
    Ok(())
}
#[test]
fn rpc_contract() {
    assert_eq!(payload("m", &[json!("arg")], "")["params"], json!(["arg"]));
    assert_eq!(payload("m", &[], "x\"\n")["params"], json!(["token:x\"\n"]));
    assert!(decode(br#"{"error":{"message":"NOT OK"}}"#).is_err());
    assert_eq!(decode(br#"{"result":"OK"}"#).unwrap(), "OK");
}
