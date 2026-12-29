//! 任务尚未落盘时也能计算路径。这里只验证词法范围，不解析或跟随软链接。
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

const ROOT: &str = "/downloads";

pub fn normalize(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut result = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::Normal(value) => result.push(value),
            _ => {}
        }
    }
    Some(result)
}

/// 只有下载根内的具体任务可进入文件操作，共享目录本身永远不属于单个任务。
#[derive(Debug)]
pub struct TaskPath(PathBuf);

impl TaskPath {
    pub fn as_path(&self) -> &Path {
        &self.0
    }
    pub fn target_dir(&self, target_root: &Path) -> Option<PathBuf> {
        let parent = self.0.strip_prefix(ROOT).ok()?.parent()?;
        let mut target = target_root.to_owned();
        if !parent.as_os_str().is_empty() {
            target.push(parent);
        }
        Some(target)
    }

    pub fn new(path: &Path) -> Option<Self> {
        let path = normalize(path)?;
        let relative = path.strip_prefix(ROOT).ok()?;
        if matches!(
            relative.as_os_str().as_encoded_bytes(),
            b"" | b"completed" | b"recycle" | b"move-failed"
        ) {
            return None;
        }
        Some(Self(path))
    }
}

#[derive(Debug)]
pub struct Task {
    pub dir: PathBuf,
    pub first: PathBuf,
    pub source: TaskPath,
    pub target: PathBuf,
    pub name: OsString,
    pub completed_dir: Option<PathBuf>,
}

/// 防止目录链接将操作引到其他任务或卷外。尚未创建的部分允许缺失。
pub fn validate_dir(path: &Path) -> std::io::Result<()> {
    for dir in path.ancestors().take_while(|p| *p != Path::new(ROOT)) {
        match std::fs::symlink_metadata(dir) {
            Ok(m) if m.is_symlink() => {
                return Err(std::io::Error::other(format!(
                    "目录为软链接: {}",
                    dir.display()
                )));
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

impl Task {
    pub fn validate_dirs(&self) -> std::io::Result<()> {
        if let Some(parent) = self.source.as_path().parent() {
            validate_dir(parent)?;
        }
        validate_dir(&self.target)
    }

    /// HTTP 的 out 可以含分类目录。只有多文件任务或带子目录的 BT 才整目录操作。
    pub fn resolve(
        dir: &Path,
        first: &Path,
        count: u64,
        bt: bool,
        target_root: &Path,
    ) -> Option<Self> {
        if count == 0
            || !(target_root == Path::new("/downloads/completed")
                || target_root == Path::new("/downloads/recycle"))
        {
            return None;
        }
        let dir = normalize(dir)?;
        dir.strip_prefix(ROOT).ok()?;
        let first = normalize(first)?;
        let relative = first.strip_prefix(&dir).ok()?;
        let top = relative.components().next()?;
        let folder = count > 1 || (bt && first.parent()? != dir);
        let path = if folder { dir.join(top) } else { first.clone() };
        let source = TaskPath::new(&path)?;
        let target = source.target_dir(target_root)?;
        let name = path.file_name()?;
        let completed_dir = folder.then(|| target.join(name));
        // 沿用 Bash 的去扩展名规则，包括以点开头的文件。
        let mut name = name.to_os_string();
        if !folder {
            use std::os::unix::ffi::{OsStrExt, OsStringExt};
            if let Some(pos) = name.as_bytes().iter().rposition(|b| *b == b'.') {
                name = OsString::from_vec(name.as_bytes()[..pos].to_vec());
            }
        }
        Some(Self {
            dir,
            first,
            source,
            target,
            name,
            completed_dir,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn reserved_roots_and_aliases() {
        for bad in [
            "/downloads/",
            "/downloads//completed",
            "/downloads/./recycle",
            "/downloads/a/../move-failed",
            "/downloads/../config",
            "/downloads2/movie",
            "movie",
        ] {
            assert!(TaskPath::new(Path::new(bad)).is_none(), "{bad}");
        }
        assert!(TaskPath::new(Path::new("/downloads/completed/movie")).is_some());
    }

    #[test]
    fn same_first_file_different_scope() {
        let resolve = |n, bt| {
            Task::resolve(
                Path::new("/downloads/./x/.."),
                Path::new("/downloads/剧集/a.b.mkv"),
                n,
                bt,
                Path::new("/downloads/completed"),
            )
            .unwrap()
        };
        let http = resolve(1, false);
        assert_eq!(http.source.0, http.first);
        assert_eq!(http.name, "a.b");
        assert_eq!(http.target, Path::new("/downloads/completed/剧集"));
        assert!(http.completed_dir.is_none());
        for task in [resolve(1, true), resolve(2, false)] {
            assert_eq!(task.source.0, Path::new("/downloads/剧集"));
            assert_eq!(
                task.completed_dir.unwrap(),
                Path::new("/downloads/completed/剧集")
            );
        }
    }

    #[test]
    fn raw_filename_and_custom_dir() {
        let first = Path::new(std::ffi::OsStr::from_bytes(b"/downloads/sub/\xff\n.iso"));
        let task = Task::resolve(
            Path::new("/downloads/sub/"),
            first,
            1,
            true,
            Path::new("/downloads/recycle"),
        )
        .unwrap();
        assert_eq!(task.name.as_bytes(), b"\xff\n");
        assert_eq!(task.target, Path::new("/downloads/recycle/sub"));
        assert_eq!(task.source.0, first);
    }

    #[test]
    fn reject_empty_and_escaped_tasks() {
        for (first, n) in [
            ("/downloads/sub/a", 0),
            ("/downloads/sub", 1),
            ("/downloads/sub/../other", 1),
            ("/downloads/sub2/a", 1),
        ] {
            assert!(
                Task::resolve(
                    Path::new("/downloads/sub"),
                    Path::new(first),
                    n,
                    false,
                    Path::new("/downloads/recycle")
                )
                .is_none()
            );
        }
        assert!(
            Task::resolve(
                Path::new(ROOT),
                Path::new("/downloads/completed/a"),
                2,
                true,
                Path::new("/downloads/recycle")
            )
            .is_none()
        );
    }
}
