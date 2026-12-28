#![deny(unsafe_code)]
#[macro_use]
mod log;
mod banner;
mod bt;
mod config;
#[cfg(test)]
mod contracts;
mod events;
mod filter;
mod init;
mod rpc;
mod storage;
mod task;
mod tracker;
mod unix;

use std::{env, io, path::Path, process::ExitCode};

fn var(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.into())
}

fn run() -> io::Result<()> {
    unix::reset_children()?;
    let mut argv = env::args_os();
    let exe = argv.next().unwrap_or_default();
    let args: Vec<_> = argv.collect();
    if let Some(kind @ ("start" | "stop" | "pause" | "completed")) =
        Path::new(&exe).file_stem().and_then(|s| s.to_str())
    {
        return events::run(kind, &args, false);
    }
    let command = args.first().and_then(|v| v.to_str()).unwrap_or_default();
    let arg = args.get(1).and_then(|v| v.to_str()).unwrap_or_default();
    match command {
        "worker" if args.len() == 5 => events::run(arg, &args[2..], true),
        "banner" => banner::print(
            Path::new(if arg.is_empty() { init::CONF } else { arg }),
            args.get(2).map_or(Path::new(init::SETTINGS), Path::new),
        ),
        "prepare" => init::prepare(),
        "configure" => init::configure(),
        "permissions" => init::permissions(),
        "service" => init::service(arg),
        "tracker" if arg == "rpc" => tracker::update_rpc(),
        "tracker" if arg == "file" => init::write_conf(
            args.get(2).map_or(Path::new(init::CONF), Path::new),
            &[("bt-tracker", tracker::fetch()?)],
        ),
        "upgrade" => config::Settings::upgrade(Path::new(init::SETTINGS)),
        _ => Err(io::Error::other("未知命令或参数错误")),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log!(ERROR, "aria2-helper", "{e}");
            ExitCode::FAILURE
        }
    }
}
