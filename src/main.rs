#![forbid(unsafe_code)]
mod config;
mod storage;
mod task;

use std::env;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;

fn output<const N: usize>(fields: [impl AsRef<OsStr>; N]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for field in fields {
        out.write_all(field.as_ref().as_bytes())?;
        out.write_all(&[0])?;
    }
    out.flush()
}

fn run() -> io::Result<ExitCode> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [cmd, path] if cmd == "settings" => {
            output(config::Settings::load(path.as_ref())?.fields())?
        }
        [cmd] if cmd == "upgrade" => config::Settings::upgrade(Path::new("/config/setting.conf"))?,
        [cmd, path] if cmd == "move-completed" => {
            use storage::Placement;
            let Some(result) = task::TaskPath::new(path.as_ref())
                .as_ref()
                .and_then(storage::complete)
            else {
                return Ok(ExitCode::FAILURE);
            };
            match result {
                Placement::Completed(path) => {
                    output([path.as_os_str(), OsStr::new(""), OsStr::new("")])?
                }
                Placement::Fallback(path, reason) => {
                    output([path.as_os_str(), OsStr::new(&reason), OsStr::new("")])?
                }
                Placement::Failed(first, second) => output(["", &first, &second])?,
            }
        }
        [cmd, path] if cmd == "check-source" => {
            if task::TaskPath::new(path.as_ref()).is_none() {
                return Ok(ExitCode::FAILURE);
            }
        }
        [cmd, dir, first, count, hash, target] if cmd == "resolve" => {
            let Some(count) = count.to_str().and_then(|s| s.parse().ok()) else {
                return Ok(ExitCode::FAILURE);
            };
            let Some(task) = task::Task::resolve(
                dir.as_ref(),
                first.as_ref(),
                count,
                hash != "null",
                target.as_ref(),
            ) else {
                return Ok(ExitCode::FAILURE);
            };
            output(task.fields())?;
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "无效的子命令或参数",
            ));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|err| {
        eprintln!("aria2-helper: {err}");
        ExitCode::FAILURE
    })
}
