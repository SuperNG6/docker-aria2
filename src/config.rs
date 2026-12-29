//! 每个选项的首个值是默认值。升级保留拼错的原文，事件只使用校验后的值。
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

const TEMPLATE: &str = include_str!("../root/aria2/conf/setting.conf");
const OPTIONS: [(&str, &[&str]); 7] = [
    ("remove-task", &["rmaria", "recycle", "delete"]),
    ("move-task", &["false", "true", "dmof"]),
    ("content-filter", &["false", "true"]),
    ("delete-empty-dir", &["true", "false"]),
    (
        "handle-torrent",
        &["backup-rename", "retain", "delete", "backup", "rename"],
    ),
    ("remove-repeat-task", &["true", "false"]),
    ("move-paused-task", &["false", "true"]),
];

pub struct Settings {
    values: [&'static str; 7],
    invalid: [Option<String>; 7],
}

impl Settings {
    fn parse(text: &str) -> io::Result<Self> {
        let mut settings = Self {
            values: OPTIONS.map(|(_, choices)| choices[0]),
            invalid: Default::default(),
        };
        let mut seen = [false; 7];
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let Some(i) = OPTIONS.iter().position(|(k, _)| *k == key) else {
                continue;
            };
            if seen[i] || value.contains(['\0', '\r']) {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!("配置键重复或值含控制符 {key}"),
                ));
            }
            seen[i] = true;
            if let Some(&choice) = OPTIONS[i].1.iter().find(|&&v| v == value) {
                settings.values[i] = choice;
            } else if !value.is_empty() {
                settings.invalid[i] = Some(value.to_owned());
            }
        }
        Ok(settings)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == ErrorKind::NotFound => Self::parse(""),
            Err(e) => Err(e),
        }
    }

    pub fn load_for_event(path: &Path) -> io::Result<Self> {
        let settings = Self::load(path)?;
        for (key, value, invalid) in settings.entries() {
            if invalid.is_some() {
                log!(
                    WARNING,
                    "配置",
                    "{} 中 {key} 无效，按 {key}={value} 处理",
                    path.display()
                );
            }
        }
        Ok(settings)
    }

    pub fn remove(&self) -> &str {
        self.values[0]
    }
    pub fn movement(&self) -> &str {
        self.values[1]
    }
    pub fn filter(&self) -> bool {
        self.values[2] == "true"
    }
    pub fn empty_dirs(&self) -> bool {
        self.values[3] == "true"
    }
    pub fn torrent(&self) -> &str {
        self.values[4]
    }
    pub fn dedup(&self) -> bool {
        self.values[5] == "true"
    }
    pub fn pause(&self) -> bool {
        self.values[6] == "true"
    }
    pub fn snapshot(&self) -> String {
        self.entries()
            .map(|(key, value, _)| format!("{key}={value}\n"))
            .collect()
    }
    pub fn from_snapshot(text: &str) -> io::Result<Self> {
        Self::parse(text)
    }
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, &'static str, Option<&str>)> {
        OPTIONS
            .iter()
            .enumerate()
            .map(|(i, &(key, _))| (key, self.values[i], self.invalid[i].as_deref()))
    }

    fn render(&self) -> String {
        let mut output = String::new();
        for line in TEMPLATE.lines() {
            if let Some((key, _)) = line.split_once('=')
                && let Some(i) = OPTIONS.iter().position(|(k, _)| *k == key)
            {
                output.push_str(key);
                output.push('=');
                output.push_str(self.invalid[i].as_deref().unwrap_or(self.values[i]));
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
            s.values,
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
        assert!(rendered.contains("remove-task=future&|=\\\n"));
        assert!(!rendered.contains("old-option"));
        assert!(!rendered.contains('\r'));
        assert_eq!(Settings::parse(&rendered).unwrap().render(), rendered);
        assert_eq!(
            s.values,
            [
                "rmaria",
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
    fn invalid_or_empty_values_use_the_first_choice() {
        for bad in ["", "typo"] {
            let text = OPTIONS.map(|(key, _)| format!("{key}={bad}")).join("\r\n");
            let s = Settings::parse(&text).unwrap();
            assert_eq!(s.remove(), "rmaria");
            assert_eq!(s.movement(), "false");
            assert!(!s.filter() && s.empty_dirs());
            assert_eq!(s.torrent(), "backup-rename");
            assert!(s.dedup() && !s.pause());
            let snapshot = s.snapshot();
            assert!(!snapshot.contains("typo"));
            assert_eq!(Settings::from_snapshot(&snapshot).unwrap().values, s.values);
            assert_eq!(s.render().contains("=typo"), !bad.is_empty());
        }
    }

    #[test]
    fn valid_overrides_survive_a_typo_in_another_option() {
        let s = Settings::parse(
            "remove-task=recycle\nmove-task=flase\ncontent-filter=true\ndelete-empty-dir=false\nhandle-torrent=retain\nremove-repeat-task=false\nmove-paused-task=true",
        ).unwrap();
        assert_eq!(s.remove(), "recycle");
        assert_eq!(s.movement(), "false");
        assert!(s.filter() && !s.empty_dirs());
        assert_eq!(s.torrent(), "retain");
        assert!(!s.dedup() && s.pause());
        assert_eq!(
            Settings::from_snapshot(&s.snapshot()).unwrap().values,
            s.values
        );
    }

    #[test]
    fn reject_ambiguous_input() {
        assert!(Settings::parse("move-task=true\nmove-task=false").is_err());
        assert!(Settings::parse("move-task=typo\nmove-task=false").is_err());
        assert!(Settings::parse("move-task=true\0false").is_err());
    }
}
