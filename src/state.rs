//! Settings and state stored in GigaSaver.ini, next to the executable.
use std::{collections::BTreeMap, fs, path::PathBuf};

pub fn dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default()
}

pub struct Ini(BTreeMap<String, String>);

impl Ini {
    pub fn load() -> Self {
        let text = fs::read_to_string(dir().join("GigaSaver.ini")).unwrap_or_default();
        Ini(text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect())
    }
    pub fn get(&self, k: &str) -> Option<&str> { self.0.get(k).map(|s| s.as_str()).filter(|s| !s.is_empty()) }
    pub fn num(&self, k: &str) -> f64 { self.get(k).and_then(|v| v.parse().ok()).filter(|v: &f64| v.is_finite()).unwrap_or(0.0) }
    pub fn on(&self, k: &str) -> bool { self.get(k) == Some("1") }
    pub fn set(&mut self, k: &str, v: impl ToString) { self.0.insert(k.into(), v.to_string()); }
    /// Writes a temporary file and swaps it in, so the ini is never left half written.
    pub fn save(&self) {
        let body: String = self.0.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        let tmp = dir().join("GigaSaver.ini.tmp");
        if fs::write(&tmp, body).is_ok() { let _ = fs::rename(&tmp, dir().join("GigaSaver.ini")); }
    }
}
