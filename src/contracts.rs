//! 仅在 tests/run.sh 创建的匿名卷中以 abc 身份运行。每个用例一个隔离容器。
use crate::{
    bt,
    config::Settings,
    events, filter, init, rpc, storage,
    task::{Task, TaskPath},
};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};
const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
fn volume() {
    assert_eq!(std::env::var("ARIA2_ISOLATED_TEST").as_deref(), Ok("yes"));
    assert!(Path::new("/tmp/tests/contracts").exists());
}
fn permissions(path: impl AsRef<Path>, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}
fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}
fn task(dir: &str, name: &str, recycle: bool) -> Task {
    let dir = Path::new(dir);
    let first = dir.join(name).join("movie.mkv");
    Task::resolve(
        dir,
        &first,
        2,
        true,
        Path::new(if recycle {
            "/downloads/recycle"
        } else {
            "/downloads/completed"
        }),
    )
    .unwrap()
}
fn fixture(name: &str, files: &[(&str, u64)]) -> TaskPath {
    let root = Path::new("/downloads").join(name);
    fs::create_dir(&root).unwrap();
    for (f, n) in files {
        fs::File::create(root.join(f)).unwrap().set_len(*n).unwrap();
    }
    TaskPath::new(&root).unwrap()
}
fn apply(root: &TaskPath, rules: &str) {
    fs::write("/config/文件过滤.conf", rules).unwrap();
    filter::apply(root, true);
}
#[test]
#[ignore]
fn filter_rules() {
    volume();
    let mixed = fixture("重复规则", &[("small", 10), ("middle", 200), ("big", 500)]);
    apply(&mixed, "min-size=20c\nmin-size=300c");
    assert_eq!(fs::read_dir(mixed.as_path()).unwrap().count(), 3);
    assert!(read("/config/logs/文件过滤日志.log").contains("重复的过滤规则 min-size"));
    let dir = fixture(
        "广告合集",
        &[
            ("movie.MKV", 5120),
            ("sample.mp4", 8192),
            ("cover.jpg", 7000),
            ("readme.txt", 7000),
            ("small.mkv", 4608),
            ("episode.srt", 7000),
            ("trailer.mp4", 7000),
            ("part.iso", 7000),
        ],
    );
    apply(
        &dir,
        "keyword-file=广告|sample\r\nmin-size=5k\r\nexclude-file=txt|jpg\ninclude-file=mkv|mp4|srt|jpg|txt\nexclude-file-regex=\".*/trailer[.]mp4\"\ninclude-file-regex='.*[.](MKV|MP4|SRT|JPG|TXT)'",
    );
    assert_eq!(fs::read_dir(dir.as_path()).unwrap().count(), 2);
    assert!(dir.as_path().join("movie.MKV").exists() && dir.as_path().join("episode.srt").exists());
    for bad in ["5X", "17179869184G"] {
        apply(&dir, &format!("min-size={bad}"));
        assert_eq!(fs::read_dir(dir.as_path()).unwrap().count(), 2);
        assert!(
            read("/config/logs/文件过滤日志.log").contains(&format!("无法识别 min-size={bad}"))
        );
    }
}
#[test]
#[ignore]
fn filter_guard() {
    volume();
    let dir = fixture("guard", &[("ad.txt", 1)]);
    let root = dir.as_path();
    apply(&dir, "exclude-file=txt");
    assert!(root.join("ad.txt").exists());
    fs::write(root.join("keep.mp4"), "keep").unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    apply(&dir, "exclude-file=txt\nkeyword-file=keep");
    assert!(
        root.join("empty").exists()
            && root.join("ad.txt").exists()
            && root.join("keep.mp4").exists()
    );
    assert!(read("/config/logs/文件过滤日志.log").contains("会删除当前任务全部文件"));
    apply(&dir, "exclude-file=txt\nkeyword-file=ad");
    assert!(!root.join("ad.txt").exists());
    assert_eq!(read(root.join("keep.mp4")), "keep");
}
#[test]
#[ignore]
fn filter_failure() {
    volume();
    let dir = fixture("failure", &[("ad.txt", 1), ("keep.mp4", 1)]);
    let locked = dir.as_path().join("locked");
    fs::create_dir(&locked).unwrap();
    for (mode, rules) in [
        (0, "exclude-file=txt"),
        (0o755, "exclude-file=[\nkeyword-file=ad"),
    ] {
        permissions(&locked, mode);
        fs::write("/config/logs/文件过滤日志.log", "").unwrap();
        apply(&dir, rules);
        assert!(read("/config/logs/文件过滤日志.log").contains("[ERROR] [过滤保护]"));
        assert!(
            locked.is_dir()
                && dir.as_path().join("ad.txt").exists()
                && dir.as_path().join("keep.mp4").exists()
        );
    }
}
#[test]
#[ignore]
fn logs() {
    volume();
    let base = fixture("locked", &[("task.aria2", 1)]);
    let src = TaskPath::new(&base.as_path().join("task")).unwrap();
    permissions(base.as_path(), 0o555);
    storage::control(&src);
    let log = read("/config/logs/delete.log");
    assert_eq!(log.lines().count(), 1);
    assert!(log.contains("[ERROR] [控制文件清理] 删除 .aria2 控制文件失败"));
    permissions(base.as_path(), 0o755);
    storage::control(&src);
    assert!(read("/config/logs/delete.log").contains("[INFO] [控制文件清理]"));
    log!(INFO, "文件过滤", "a\\test\nb\r\x1b");
    let text = read("/config/logs/文件过滤日志.log");
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("a\\test\\nb\\r\\e") && !text.contains('\x1b'));
    let control = base.as_path().join("task.aria2");
    fs::write(&control, "again").unwrap();
    permissions("/config/logs/delete.log", 0o444);
    storage::control(&src);
    assert!(!control.exists());
}
#[test]
#[ignore]
fn parts() {
    volume();
    let t = task("/downloads", "movie", true);
    let dir = Path::new("/downloads/movie.aria2.parts");
    let name = format!("{HASH}.2");
    fs::create_dir(t.source.as_path()).unwrap();
    fs::create_dir(dir).unwrap();
    let source = dir.join(&name);
    fs::write(&source, format!("aria2-parts/1 {name} 0 8192 16384\nDATA")).unwrap();
    let invalid = format!("{HASH}.backup.2");
    fs::write(
        dir.join(&invalid),
        format!("aria2-parts/1 {invalid} 0 8192 16384\nDATA"),
    )
    .unwrap();
    fs::write(dir.join(format!("{HASH}.3")), "user").unwrap();
    symlink(&source, dir.join(format!("{HASH}.4"))).unwrap();
    fs::write(dir.join("other"), "other").unwrap();
    permissions(dir, 0o555);
    bt::parts(&t, Some(HASH), None);
    assert!(source.exists() && read("/config/logs/delete.log").contains("[WARNING] [分片清理]"));
    permissions(dir, 0o755);
    storage::recycle(&t, "0123456789abcdef", Some(HASH)).unwrap();
    let dest = Path::new("/downloads/recycle/movie.aria2.parts").join(&name);
    assert!(dest.exists() && !source.exists());
    assert!(dir.join(invalid).exists() && dir.join(format!("{HASH}.4")).is_symlink());
    assert_eq!(read(dir.join(format!("{HASH}.3"))), "user");
    assert_eq!(read(dir.join("other")), "other");
    fs::write(&source, read(&dest)).unwrap();
    fs::write(&dest, "OLD").unwrap();
    bt::parts(&t, Some(HASH), Some(Path::new("/downloads/recycle/movie")));
    assert!(source.exists() && read(&dest) == "OLD");
    assert!(read("/config/logs/recycle.log").contains("[WARNING] [分片回收]"));
    fs::create_dir(t.source.as_path()).unwrap();
    storage::remove(&t, Some(HASH)).unwrap();
    assert!(!source.exists());

    // 移动选项拼错时不执行过滤或移动，仍清理控制文件和本任务的有效分片。
    fs::write(init::SETTINGS, "move-task=flase\ncontent-filter=true\n").unwrap();
    fs::write("/config/文件过滤.conf", "exclude-file=txt\n").unwrap();
    let movie = fixture("movie", &[("movie.mkv", 8), ("keep.txt", 4)]);
    fs::write("/downloads/movie.aria2", "CONTROL").unwrap();
    fs::write(&source, format!("aria2-parts/1 {name} 0 1 16384\nX")).unwrap();
    let other = format!("{}.2", "b".repeat(40));
    fs::write(
        dir.join(&other),
        format!("aria2-parts/1 {other} 0 1 16384\nY"),
    )
    .unwrap();
    events::test_finish(task("/downloads", "movie", false), HASH).unwrap();
    assert!(movie.as_path().join("movie.mkv").is_file());
    assert!(movie.as_path().join("keep.txt").is_file());
    assert!(!Path::new("/downloads/completed/movie").exists());
    assert!(!Path::new("/downloads/movie.aria2").exists() && !source.exists());
    assert!(dir.join(other).is_file());
    assert_eq!(read(dir.join(format!("{HASH}.3"))), "user");

    // 重名后时间戳放不下时，主目录、分片和日志必须使用同一个 GID 落点。
    let long = "剧".repeat(80);
    let t = task("/downloads", &long, true);
    let gid = "0123456789abcdef";
    let old = t.target.join(&long);
    let dest = t.target.join(gid);
    fs::create_dir(&old).unwrap();
    fs::write(old.join("keep"), "old").unwrap();
    fs::create_dir(t.source.as_path()).unwrap();
    fs::write(&t.first, "new").unwrap();
    let parts = storage::suffix(t.source.as_path(), ".aria2.parts");
    fs::create_dir(&parts).unwrap();
    fs::write(
        parts.join(&name),
        format!("aria2-parts/1 {name} 0 1 16384\nX"),
    )
    .unwrap();
    storage::recycle(&t, gid, Some(HASH)).unwrap();
    assert_eq!(read(old.join("keep")), "old");
    assert_eq!(read(dest.join("movie.mkv")), "new");
    assert!(storage::suffix(&dest, ".aria2.parts").join(name).is_file());
    assert!(!parts.exists() && !t.source.as_path().exists());
    let log = read("/config/logs/recycle.log");
    assert!(log.contains(&format!(
        "{} -> {}",
        t.source.as_path().display(),
        dest.display()
    )));
    assert!(!log.contains("回收失败转删除"));
}
#[test]
#[ignore]
fn move_fallback() {
    volume();
    fs::write(init::SETTINGS, "move-task=true\n").unwrap();
    let src = fixture("fallback", &[("keep.mp4", 10)]);
    let hash = format!("{HASH}.2");
    let parts = Path::new("/downloads/fallback.aria2.parts");
    fs::create_dir(parts).unwrap();
    fs::write(
        parts.join(&hash),
        format!("aria2-parts/1 {hash} 0 8192 16384\nDATA"),
    )
    .unwrap();
    fs::write("/downloads/fallback.aria2", "CONTROL").unwrap();
    fs::create_dir("/downloads/move-failed").unwrap();
    permissions("/downloads/completed", 0o555);
    permissions("/downloads/move-failed", 0o555);
    let run = || events::test_finish(task("/downloads", "fallback", false), HASH);
    assert!(run().is_err());
    let history = read("/config/logs/move.log");
    let (primary, fallback) = history.split_once("[ERROR] [移动回退]").unwrap();
    assert_eq!(primary.matches("[ERROR] [文件移动]").count(), 1);
    assert!(primary.contains("Permission denied") && fallback.contains("Permission denied"));
    assert!(!history.contains('\x1b'));
    assert!(src.as_path().join("keep.mp4").exists());
    assert!(!Path::new("/downloads/fallback.aria2").exists() && !parts.exists());
    // 为回退成功的情形重新准备控制文件和分片。
    fs::write("/downloads/fallback.aria2", "CONTROL").unwrap();
    fs::create_dir(parts).unwrap();
    fs::write(
        parts.join(&hash),
        format!("aria2-parts/1 {hash} 0 8192 16384\nDATA"),
    )
    .unwrap();
    permissions("/downloads/move-failed", 0o755);
    run().unwrap();
    assert!(!Path::new("/downloads/fallback.aria2").exists() && !parts.exists());
    assert!(Path::new("/downloads/move-failed/fallback/keep.mp4").is_file());
    assert!(!read("/config/logs/move.log").contains("空间不足"));
    permissions("/downloads/completed", 0o755);
    fs::create_dir_all("/downloads/sub/task").unwrap();
    fs::write("/downloads/completed/sub", "file").unwrap();
    events::test_finish(task("/downloads/sub", "task", false), HASH).unwrap();
    assert!(read("/config/logs/move.log").contains("无法创建目标文件夹"));

    // 只有回退时才检查链接。主目标成功不受影响，两处失败保留源文件。
    let fallback = "/downloads/move-failed";
    fs::rename(fallback, "/downloads/saved").unwrap();
    symlink("/downloads/saved", fallback).unwrap();
    let normal = fixture("normal", &[("keep", 1)]);
    events::test_finish(task("/downloads", "normal", false), HASH).unwrap();
    assert!(!normal.as_path().exists() && Path::new("/downloads/completed/normal/keep").is_file());
    permissions("/downloads/completed", 0o555);
    let kept = fixture("blocked", &[("keep", 1)]);
    assert!(events::test_finish(task("/downloads", "blocked", false), HASH).is_err());
    assert!(kept.as_path().join("keep").is_file());
    assert!(!Path::new("/downloads/saved/blocked").exists());
    assert!(Path::new("/downloads/saved/fallback/keep.mp4").is_file());
    assert!(read("/config/logs/move.log").contains("目录为软链接: /downloads/move-failed"));
}
#[test]
#[ignore]
fn paths() {
    volume();
    symlink("/tmp", "/downloads/redirect").unwrap();
    assert!(
        task("/downloads/redirect", "outside", false)
            .validate_dirs()
            .is_err()
    );
    for dir in [
        "/downloads",
        "/downloads/",
        "/downloads/./",
        "/downloads/category/..",
    ] {
        let t = task(dir, "剧集 name", false);
        assert_eq!(t.source.as_path(), Path::new("/downloads/剧集 name"));
        assert_eq!(t.target, Path::new("/downloads/completed"));
    }
    for bad in [
        "/downloads",
        "/downloads//completed",
        "/downloads/./recycle",
        "/downloads/a/../move-failed",
        "/downloads/../config",
    ] {
        assert!(TaskPath::new(Path::new(bad)).is_none());
    }
}
#[test]
#[ignore]
fn torrent() {
    volume();
    // 关闭新元数据保存后，旧卷中已有的种子仍按配置处理。
    assert_eq!(std::env::var("SMD").as_deref(), Ok("false"));
    let dir = Path::new("/downloads");
    let source = dir.join(format!("{HASH}.torrent"));
    let backup = Path::new("/config/backup-torrent");
    let t = task("/downloads", "movie", false);
    for (mode, target) in [
        ("retain", source.clone()),
        ("rename", dir.join("movie.torrent")),
        ("backup", backup.join(format!("{HASH}.torrent"))),
        ("backup-rename", backup.join("movie.torrent")),
        ("future", backup.join("movie.torrent")),
        ("delete", PathBuf::new()),
    ] {
        fs::write(&source, "torrent").unwrap();
        let settings = Settings::from_snapshot(&format!("handle-torrent={mode}")).unwrap();
        bt::torrent(&t, Some(HASH), settings.torrent()).unwrap();
        if mode != "delete" {
            assert_eq!(read(&target), "torrent");
            fs::remove_file(target).unwrap();
        }
        assert!(!source.exists());
    }
    fs::write(&source, "keep").unwrap();
    permissions(backup, 0o555);
    assert!(bt::torrent(&t, Some(HASH), "backup-rename").is_err());
    assert_eq!(read(&source), "keep");
}
#[test]
#[ignore]
fn config_failure() {
    volume();
    let path = Path::new(init::SETTINGS);
    let before = "move-task=dmof\nremove-task=recycle\n";
    fs::write(path, before).unwrap();
    permissions("/config", 0o555);
    assert!(Settings::upgrade(path).is_err());
    let output = Command::new("aria2-helper")
        .arg("prepare")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("无法更新配置"));
    assert_eq!(read(path), before);
    assert!(
        !fs::read_dir("/config").unwrap().any(|e| e
            .unwrap()
            .path()
            .extension()
            .is_some_and(|s| s == "new"))
    );
}
#[test]
#[ignore]
fn config_crlf() {
    volume();
    let path = Path::new(init::SETTINGS);
    fs::write(path, "move-task=true\r\nremove-task=recycle\r\n").unwrap();
    let s = Settings::load(path).unwrap();
    assert_eq!(s.movement(), "true");
    assert_eq!(s.remove(), "recycle");
    let out = Command::new("aria2-helper").arg("banner").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("move-task=true"));
    Settings::upgrade(path).unwrap();
    assert!(!read(path).contains('\r') && read(path).contains("move-task=true\n"));
}
#[test]
#[ignore]
fn a2b_scheme() {
    volume();
    assert!(init::has_a2b());
    for (conf, expected) in [
        (
            "#rpc-secure=true\nrpc-secure=false",
            "http://127.0.0.1:6800/jsonrpc",
        ),
        ("rpc-secure=true\n", "https://127.0.0.1:6800/jsonrpc"),
        ("rpc-secure\r\n", "https://127.0.0.1:6800/jsonrpc"),
        ("rpc-secure=\n", "https://127.0.0.1:6800/jsonrpc"),
    ] {
        assert_eq!(rpc::address(init::secure(conf)), expected);
    }
}

#[test]
fn history_default_preserves_explicit_config() {
    use crate::init::history_default_arg;
    assert_eq!(
        history_default_arg("bt-min-file-size=0\n"),
        Some("--download-history-db=/config/download-history.db")
    );
    assert_eq!(history_default_arg("download-history-db=\n"), None);
    assert_eq!(
        history_default_arg("download-history-db=/config/custom.db\n"),
        None
    );
    assert_eq!(
        history_default_arg("# download-history-db=\n"),
        Some("--download-history-db=/config/download-history.db")
    );
}
