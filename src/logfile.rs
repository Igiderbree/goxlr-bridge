//! Rolling log file next to the configuration: logs\goxlr-bridge.log (1 MB, 3 files).

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
};

const MAX_BYTES: u64 = 1_000_000;
const KEEP: usize = 3;

pub struct LogFile {
    path: PathBuf,
    file: Option<File>,
    size: u64,
}

impl LogFile {
    pub fn open(dir: &std::path::Path) -> LogFile {
        let path = dir.join("logs").join("goxlr-bridge.log");
        let _ = fs::create_dir_all(path.parent().unwrap());
        let mut l = LogFile { path, file: None, size: 0 };
        l.reopen();
        l
    }

    fn reopen(&mut self) {
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        self.size = fs::metadata(&self.path).map_or(0, |m| m.len());
    }

    fn rotate(&mut self) {
        self.file = None;
        for i in (1..KEEP).rev() {
            let from = if i == 1 { self.path.clone() } else { self.path.with_extension(format!("log.{}", i - 1)) };
            let to = self.path.with_extension(format!("log.{i}"));
            let _ = fs::rename(from, to);
        }
        self.reopen();
    }

    pub fn write_line(&mut self, line: &str) {
        if self.size > MAX_BYTES {
            self.rotate();
        }
        if let Some(f) = self.file.as_mut() {
            if writeln!(f, "{line}").is_ok() {
                self.size += line.len() as u64 + 1;
            }
        }
    }
}
