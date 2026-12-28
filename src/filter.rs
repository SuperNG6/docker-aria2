//! 在源目录进行一次完整预检，再执行已通过保护检查的候选列表。
use crate::{task::TaskPath, unix::Ere};
use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

fn minimum(value: &str) -> Option<u64> {
    let (digits, unit) = match value.as_bytes().last()? {
        b'0'..=b'9' => (value, 512),
        suffix => (
            value.get(..value.len() - 1)?,
            match suffix {
                b'c' => 1,
                b'w' => 2,
                b'b' => 512,
                b'k' | b'K' => 1024,
                b'm' | b'M' => 1 << 20,
                b'g' | b'G' => 1 << 30,
                _ => return None,
            },
        ),
    };
    if digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits
        .parse::<u64>()
        .ok()?
        .checked_mul(unit)
        .filter(|&x| x <= 1 << 62)
}
#[derive(Default)]
struct Rules {
    minimum: u64,
    patterns: Vec<(Ere, bool)>,
}
impl Rules {
    fn parse(text: &str) -> io::Result<Self> {
        let mut rules = Self::default();
        let mut seen = std::collections::HashSet::new();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            if value.is_empty() {
                continue;
            }
            let pattern = match key {
                "min-size" => {
                    rules.minimum = minimum(value).unwrap_or_else(|| {
                        log!(
                            WARNING,
                            "过滤规则",
                            "无法识别 min-size={value}，已忽略该规则"
                        );
                        0
                    });
                    String::new()
                }
                "include-file" | "exclude-file" => format!(r".*\.({value})"),
                "keyword-file" => format!(".*/[^/]*({value})[^/]*"),
                "include-file-regex" | "exclude-file-regex" => ['\'', '"']
                    .into_iter()
                    .find_map(|q| value.strip_prefix(q)?.strip_suffix(q))
                    .unwrap_or(value)
                    .to_owned(),
                _ => continue,
            };
            if !seen.insert(key) {
                return Err(io::Error::other(format!("重复的过滤规则 {key}")));
            }
            if !pattern.is_empty() {
                rules
                    .patterns
                    .push((Ere::compile(&pattern)?, key.starts_with("include-")));
            }
        }
        Ok(rules)
    }
    fn excludes(&self, path: &Path, size: u64) -> io::Result<bool> {
        if size < self.minimum {
            return Ok(true);
        }
        for (re, include) in &self.patterns {
            if re.matches(path.as_os_str())? != *include {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

struct Candidate {
    path: PathBuf,
    dev: u64,
    ino: u64,
}
impl Candidate {
    fn new(path: PathBuf, meta: &fs::Metadata) -> Self {
        Self {
            path,
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
    fn delete(self, dir: bool) -> io::Result<bool> {
        let path = self.path;
        let category = if dir {
            "空目录清理"
        } else {
            "文件过滤"
        };
        let result = fs::symlink_metadata(&path).and_then(|meta| {
            if meta.dev() != self.dev || meta.ino() != self.ino || meta.file_type().is_symlink() {
                return Err(io::Error::other("预检后路径已变化"));
            }
            if dir {
                fs::remove_dir(&path)
            } else {
                fs::remove_file(&path)
            }
        });
        match result {
            Ok(()) => {
                log!(INFO, category, "已过滤删除: {}", path.display());
                Ok(true)
            }
            Err(e) if dir && e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(false),
            Err(e) => {
                log!(ERROR, category, "过滤删除失败: {}（{e}）", path.display());
                Err(e)
            }
        }
    }
}

enum Plan {
    Skip,
    Blocked(usize),
    Ready {
        total: usize,
        files: Vec<Candidate>,
        dirs: Vec<Candidate>,
    },
}
fn scan(root: &Path, rules: &Rules, empty: bool) -> io::Result<Plan> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Ok(Plan::Skip);
    }
    log!(INFO, "过滤检查", "正在检查任务文件: {}", root.display());
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let mut total = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let meta = entry.metadata()?;
            if meta.is_dir() {
                pending.push(path.clone());
                if empty {
                    dirs.push(Candidate::new(path, &meta));
                }
            } else if meta.is_file() {
                total += 1;
                if rules.excludes(&path, meta.len())? {
                    files.push(Candidate::new(path, &meta));
                }
            }
        }
    }
    if total < 2 {
        return Ok(Plan::Skip);
    }
    if files.len() == total {
        return Ok(Plan::Blocked(total));
    }
    Ok(Plan::Ready { total, files, dirs })
}
pub fn apply(source: &TaskPath, empty: bool) {
    let root = source.as_path();
    let plan = fs::read_to_string("/config/文件过滤.conf")
        .and_then(|text| Rules::parse(&text))
        .and_then(|rules| scan(root, &rules, empty));
    match plan {
        Ok(Plan::Skip) => {}
        Ok(Plan::Blocked(total)) => log!(
            WARNING,
            "过滤保护",
            "过滤规则会删除当前任务全部文件（{total} 个），已跳过本次文件过滤: {}",
            root.display()
        ),
        Err(e) => log!(
            ERROR,
            "过滤保护",
            "无法预检过滤结果（/config/文件过滤.conf），已跳过本次过滤: {}（{e}）",
            root.display()
        ),
        Ok(Plan::Ready {
            total,
            files,
            mut dirs,
        }) => {
            let (mut removed, mut cleared, mut failed) = (0usize, 0usize, 0usize);
            // 子目录后发现，逆序只用 rmdir 清空，绝不递归删除目录。
            dirs.reverse();
            for (dir, candidates) in [(false, files), (true, dirs)] {
                for item in candidates {
                    match item.delete(dir) {
                        Ok(true) if dir => cleared += 1,
                        Ok(true) => removed += 1,
                        Ok(false) => {}
                        Err(_) => failed += 1,
                    }
                }
            }
            let summary = format!(
                "{} · 扫描 {total} 个文件，删除 {removed} 个，保留 {} 个，清理空目录 {cleared} 个",
                root.display(),
                total - removed
            );
            if failed == 0 {
                log!(INFO, "过滤结果", "✓ {summary}");
            } else {
                log!(
                    WARNING,
                    "过滤结果",
                    "{summary}，{failed} 项失败，详见 /config/logs/文件过滤日志.log"
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn size_units() {
        for (s, n) in [
            ("1", 512),
            ("05k", 5120),
            ("2M", 2 << 20),
            ("4c", 4),
            ("1w", 2),
        ] {
            assert_eq!(minimum(s), Some(n));
        }
        for s in ["", "-1", "5X", "1.5M", "17179869184G"] {
            assert_eq!(minimum(s), None);
        }
    }
    #[test]
    fn duplicate_minimum_blocks_filtering() {
        for rules in ["min-size=20c\nmin-size=300c", "min-size=300c\nmin-size=20c"] {
            assert!(Rules::parse(rules).is_err());
        }
    }
    #[test]
    fn rules() {
        let rules=Rules::parse("keyword-file=广告|sample\r\nexclude-file=txt|jpg\r\nmin-size=5k\ninclude-file-regex=\".*[.](mkv|mp4)\"").unwrap();
        for (name, n, expected) in [
            ("正片.MKV", 5120, false),
            ("sample.mkv", 6000, true),
            ("a.mp4", 4608, true),
            ("说明.txt", 6000, true),
        ] {
            assert_eq!(
                rules.excludes(&Path::new("/广告").join(name), n).unwrap(),
                expected
            );
        }
        assert!(Rules::parse("exclude-file=[").is_err());
    }
}

/// 用旧版 GNU find 对同一目录做只读差分，避免用生产函数生成期望结果。
#[cfg(test)]
#[test]
fn compare_gnu_find() {
    use std::{collections::BTreeSet, os::unix::ffi::OsStrExt, process::Command};
    let dir = std::env::temp_dir().join(format!("aria2-filter-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let root = dir.join("广告合集");
    fs::create_dir(&root).unwrap();
    for name in [
        "a.MKV",
        "ad.txt",
        "标题 名字.MP4",
        "sample.mkv",
        "换\n行.txt",
        "说明.TXT",
        "___padding_file_1_",
        "[广告]电影.mp4",
        "trailer.jpg",
    ] {
        fs::write(root.join(name), "data").unwrap();
    }
    for (rule, pattern, invert) in [
        ("exclude-file=txt|jpg", r".*\.(txt|jpg)", false),
        ("include-file=mkv|mp4", r".*\.(mkv|mp4)", true),
        (
            "keyword-file=广告|sample",
            ".*/[^/]*(广告|sample)[^/]*",
            false,
        ),
        (
            "exclude-file-regex=(.*/)_+(padding)(_*)(file)(.*)(_+)",
            "(.*/)_+(padding)(_*)(file)(.*)(_+)",
            false,
        ),
        (
            "include-file-regex=.*/[^/]+[.](mp4|mkv)",
            ".*/[^/]+[.](mp4|mkv)",
            true,
        ),
    ] {
        let mut cmd = Command::new("find");
        cmd.arg(&root)
            .args(["-type", "f", "-regextype", "posix-extended"]);
        if invert {
            cmd.arg("!");
        }
        let output = cmd.args(["-iregex", pattern, "-print0"]).output().unwrap();
        assert!(output.status.success());
        let expected: BTreeSet<_> = output
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(|p| PathBuf::from(std::ffi::OsStr::from_bytes(p)))
            .collect();
        let Plan::Ready { files, .. } = scan(&root, &Rules::parse(rule).unwrap(), false).unwrap()
        else {
            panic!("{rule}")
        };
        let actual: BTreeSet<_> = files.into_iter().map(|f| f.path).collect();
        assert_eq!(actual, expected, "{rule}");
    }
    fs::remove_dir_all(dir).unwrap();
}
