//! 模板同时定义升级后的排版和默认值。保留未知的策略值，让使用方拒绝危险操作。
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

const TEMPLATE: &str = include_str!("../root/aria2/conf/setting.conf");
// 模板负责默认值，键的顺序只在本模块内使用。
const KEYS: [&str; 7] = [
    "remove-task",
    "move-task",
    "content-filter",
    "delete-empty-dir",
    "handle-torrent",
    "remove-repeat-task",
    "move-paused-task",
];

fn entries(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| line.split_once('='))
}

#[derive(Debug)]
pub struct Settings([String; 7]);

impl Settings {
    fn parse(text: &str) -> io::Result<Self> {
        let mut values = KEYS.map(|key| {
            entries(TEMPLATE)
                .find(|(k, _)| *k == key)
                .expect("模板缺少配置项")
                .1
                .to_owned()
        });
        let mut seen = [false; 7];
        for (key, value) in entries(text) {
            let Some(i) = KEYS.iter().position(|k| *k == key) else {
                continue;
            };
            if seen[i] || value.contains(['\0', '\r']) {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!("配置键重复或值含控制符 {key}"),
                ));
            }
            seen[i] = true;
            if !value.is_empty() {
                values[i] = value.to_owned();
            }
        }
        Ok(Self(values))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == ErrorKind::NotFound => Self::parse(""),
            Err(e) => Err(e),
        }
    }

    pub fn remove(&self) -> &str {
        &self.0[0]
    }
    pub fn movement(&self) -> &str {
        &self.0[1]
    }
    pub fn filter(&self) -> bool {
        self.0[2] == "true"
    }
    pub fn empty_dirs(&self) -> bool {
        self.0[3] == "true"
    }
    pub fn torrent(&self) -> &str {
        &self.0[4]
    }
    pub fn dedup(&self) -> bool {
        self.0[5] == "true"
    }
    pub fn pause(&self) -> bool {
        self.0[6] == "true"
    }
    pub fn snapshot(&self) -> String {
        self.render()
    }
    pub fn from_snapshot(text: &str) -> io::Result<Self> {
        Self::parse(text)
    }
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, &str)> {
        KEYS.into_iter().zip(self.0.iter().map(String::as_str))
    }

    fn render(&self) -> String {
        let mut output = String::new();
        for line in TEMPLATE.lines() {
            if let Some((key, _)) = line.split_once('=')
                && let Some(i) = KEYS.iter().position(|k| *k == key)
            {
                output.push_str(key);
                output.push('=');
                output.push_str(&self.0[i]);
            } else {
                output.push_str(line);
            }
            output.push('\n');
        }
        output
    }

    /// 在同一目录独占创建临时文件，写入和同步都成功后才替换持久化配置。
    pub fn upgrade(path: &Path) -> io::Result<()> {
        let content = Self::load(path)?.render();
        replace(path, &content)
    }
}

pub fn replace(path: &Path, content: &str) -> io::Result<()> {
    let tmp = path.with_extension(format!("conf.{}.new", std::process::id()));
    let mut file = File::create_new(&tmp)?;
    let result = match fs::metadata(path) {
        Ok(m) => file.set_permissions(m.permissions()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
    .and_then(|_| file.write_all(content.as_bytes()))
    .and_then(|_| file.sync_all())
    .and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_match_template() {
        let s = Settings::parse("").unwrap();
        assert_eq!(s.render(), TEMPLATE);
        assert_eq!(
            s.0,
            [
                "rmaria",
                "false",
                "false",
                "true",
                "backup-rename",
                "true",
                "false"
            ]
        );
    }
    #[test]
    fn upgrade_and_reload() {
        let s = Settings::parse(
            "remove-task=future&|=\\\r\nmove-task=dmof\r\ncontent-filter=\r\nold-option=true",
        )
        .unwrap();
        let rendered = s.render();
        assert!(!rendered.contains("old-option"));
        assert!(!rendered.contains('\r'));
        assert_eq!(Settings::parse(&rendered).unwrap().render(), rendered);
        assert_eq!(
            s.0,
            [
                "future&|=\\",
                "dmof",
                "false",
                "true",
                "backup-rename",
                "true",
                "false"
            ]
        );
    }
    #[test]
    fn reject_ambiguous_input() {
        assert!(Settings::parse("move-task=true\nmove-task=false").is_err());
        assert!(Settings::parse("move-task=true\0false").is_err());
    }
}
