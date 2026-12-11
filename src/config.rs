use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Modified,
    Created,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Refresh {
    #[default]
    Interval,
    Watch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub target: String,
    pub sources: Vec<String>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub max_files: usize,
    pub max_age_days: u32,
    pub max_depth: usize,
    pub include_hidden: bool,
    pub link_sources: bool,
    pub sort_by: SortBy,
    pub refresh: Refresh,
    pub interval_secs: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            target: "~/Recent".into(),
            sources: vec!["~/Downloads".into()],
            include: vec![],
            exclude: vec![
                "**/node_modules/**".into(),
                "**/.git/**".into(),
                "**/vendor/**".into(),
                ".DS_Store".into(),
                "*.tmp".into(),
                "*.crdownload".into(),
            ],
            max_files: 50,
            max_age_days: 0,
            max_depth: 0,
            include_hidden: false,
            link_sources: false,
            sort_by: SortBy::Modified,
            refresh: Refresh::Interval,
            interval_secs: 300,
        }
    }
}

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    if p == "~" {
        home()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home().join(rest)
    } else {
        PathBuf::from(p)
    }
}

pub fn config_path() -> PathBuf {
    home().join(".config/freshly/config.toml")
}

impl Config {
    pub fn load() -> Result<Self> {
        Self::load_from(&config_path())
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, toml::to_string_pretty(self)?)
            .with_context(|| format!("writing {}", path.display()))
    }

    pub fn target_path(&self) -> PathBuf {
        expand(&self.target)
    }

    pub fn missing_sources(&self) -> Vec<&str> {
        self.sources
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && !expand(s).is_dir())
            .collect()
    }

    pub fn source_dirs(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for s in self
            .sources
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            let path = expand(s);
            if path.is_dir() {
                out.push(path);
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_sources_lists_non_folders() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().to_string_lossy().into_owned();
        let cfg = Config {
            sources: vec![dir, "  ".into(), "/nope/*/x".into()],
            ..Config::default()
        };
        assert_eq!(cfg.missing_sources(), ["/nope/*/x"]);
    }
}
