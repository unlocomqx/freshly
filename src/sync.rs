use crate::config::{Config, SortBy, expand};
use anyhow::{Context as _, Result};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use walkdir::WalkDir;

const SENTINEL: &str = "__freshly_dir__";

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub time: SystemTime,
}

#[derive(Debug, Clone)]
pub struct Planned {
    pub name: String,
    pub entry: Entry,
}

#[derive(Debug, Default, Clone)]
pub struct SyncReport {
    pub linked: usize,
    pub kept: usize,
    pub removed: usize,
    pub errors: Vec<String>,
}

struct Patterns {
    by_path: GlobSet,
    by_name: GlobSet,
    empty: bool,
}

impl Patterns {
    fn new(patterns: &[String]) -> Result<Self> {
        let mut by_path = GlobSetBuilder::new();
        let mut by_name = GlobSetBuilder::new();
        let mut empty = true;
        for p in patterns.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
            empty = false;
            if p.contains('/') {
                let p = expand(p).to_string_lossy().into_owned();
                let glob = GlobBuilder::new(&p)
                    .literal_separator(true)
                    .build()
                    .with_context(|| format!("invalid pattern {p}"))?;
                by_path.add(glob);
            } else {
                let glob = GlobBuilder::new(p)
                    .build()
                    .with_context(|| format!("invalid pattern {p}"))?;
                by_name.add(glob);
            }
        }
        Ok(Self {
            by_path: by_path.build()?,
            by_name: by_name.build()?,
            empty,
        })
    }

    fn matches_file(&self, path: &Path) -> bool {
        self.by_path.is_match(path)
            || path
                .file_name()
                .is_some_and(|name| self.by_name.is_match(name))
    }

    fn matches_dir(&self, path: &Path) -> bool {
        self.matches_file(path) || self.by_path.is_match(path.join(SENTINEL))
    }
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

/// Newest files across all sources, filtered and capped by the config.
pub fn collect(cfg: &Config) -> Result<Vec<Entry>> {
    let include = Patterns::new(&cfg.include)?;
    let exclude = Patterns::new(&cfg.exclude)?;
    let target = cfg.target_path();
    let target_real = fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
    let cutoff = (cfg.max_age_days > 0)
        .then(|| SystemTime::now() - Duration::from_secs(u64::from(cfg.max_age_days) * 86_400));

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in cfg.source_dirs() {
        let mut walk = WalkDir::new(&root);
        if cfg.max_depth > 0 {
            walk = walk.max_depth(cfg.max_depth);
        }
        let iter = walk.into_iter().filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let path = e.path();
            if !cfg.include_hidden && is_hidden(path) {
                return false;
            }
            if e.file_type().is_dir() {
                return path != target && path != target_real && !exclude.matches_dir(path);
            }
            true
        });
        for entry in iter.flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if exclude.matches_file(path) || (!include.empty && !include.matches_file(path)) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let time = match cfg.sort_by {
                SortBy::Modified => meta.modified(),
                SortBy::Created => meta.created().or_else(|_| meta.modified()),
            };
            let Ok(time) = time else { continue };
            if cutoff.is_some_and(|c| time < c) {
                continue;
            }
            if seen.insert(path.to_path_buf()) {
                out.push(Entry {
                    path: entry.into_path(),
                    time,
                });
            }
        }
    }
    out.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.path.cmp(&b.path)));
    if cfg.max_files > 0 {
        out.truncate(cfg.max_files);
    }
    Ok(out)
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Assigns each entry a unique link name, avoiding `reserved` names.
pub fn plan(entries: Vec<Entry>, reserved: &HashSet<String>) -> Vec<Planned> {
    let mut taken: HashSet<String> = reserved.clone();
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let name = entry
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parent = entry
            .path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (stem, ext) = split_name(&name);
        let mut candidate = name.clone();
        if taken.contains(&candidate) {
            candidate = format!("{stem} ({parent}){ext}");
        }
        let mut n = 2;
        while taken.contains(&candidate) {
            candidate = format!("{stem} ({parent} {n}){ext}");
            n += 1;
        }
        taken.insert(candidate.clone());
        out.push(Planned {
            name: candidate,
            entry,
        });
    }
    out
}

fn file_name(p: &Path) -> Option<String> {
    p.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// Unique link name for each source dir, avoiding `reserved` names.
pub fn folder_names(dirs: &[PathBuf], reserved: &HashSet<String>) -> Vec<String> {
    let mut taken = reserved.clone();
    dirs.iter()
        .map(|d| {
            let base = file_name(d).unwrap_or_else(|| "root".into());
            let parent = d.parent().and_then(file_name).unwrap_or_default();
            let mut candidate = base.clone();
            if taken.contains(&candidate) {
                candidate = format!("{base} ({parent})");
            }
            let mut n = 2;
            while taken.contains(&candidate) {
                candidate = format!("{base} ({parent} {n})");
                n += 1;
            }
            taken.insert(candidate.clone());
            candidate
        })
        .collect()
}

fn real_names(target: &Path) -> HashSet<String> {
    let Ok(rd) = fs::read_dir(target) else {
        return HashSet::new();
    };
    rd.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// What `sync` would link, without touching the target folder.
/// Folder links come first, then the newest files.
pub fn preview(cfg: &Config) -> Result<Vec<Planned>> {
    let mut reserved = real_names(&cfg.target_path());
    let mut out = Vec::new();
    if cfg.link_sources {
        let dirs = cfg.source_dirs();
        for (name, path) in folder_names(&dirs, &reserved).into_iter().zip(dirs) {
            let Some(time) = fs::metadata(&path).and_then(|m| m.modified()).ok() else {
                continue;
            };
            reserved.insert(name.clone());
            out.push(Planned {
                name,
                entry: Entry { path, time },
            });
        }
    }
    out.extend(plan(collect(cfg)?, &reserved));
    Ok(out)
}

pub fn sync(cfg: &Config) -> Result<SyncReport> {
    let target = cfg.target_path();
    fs::create_dir_all(&target).with_context(|| format!("creating {}", target.display()))?;
    let planned = preview(cfg)?;
    let mut wanted: HashMap<&str, &Entry> = planned
        .iter()
        .map(|p| (p.name.as_str(), &p.entry))
        .collect();

    let mut report = SyncReport::default();
    for item in fs::read_dir(&target)?.flatten() {
        if !item.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        let link = item.path();
        let current = fs::read_link(&link).ok();
        match wanted.get(name.as_str()) {
            Some(e) if current.as_deref() == Some(e.path.as_path()) => {
                set_times(&link, e.time, &mut report);
                wanted.remove(name.as_str());
                report.kept += 1;
            }
            _ => match fs::remove_file(&link) {
                Ok(()) => report.removed += 1,
                Err(err) => report.errors.push(format!("{}: {err}", link.display())),
            },
        }
    }

    for (name, entry) in wanted {
        let link = target.join(name);
        match std::os::unix::fs::symlink(&entry.path, &link) {
            Ok(()) => {
                set_times(&link, entry.time, &mut report);
                report.linked += 1;
            }
            Err(err) => report.errors.push(format!("{}: {err}", link.display())),
        }
    }
    Ok(report)
}

fn set_times(link: &Path, time: SystemTime, report: &mut SyncReport) {
    let times = fs::FileTimes::new().set_accessed(time).set_modified(time);
    if let Err(err) = fs::set_times_nofollow(link, times) {
        report.errors.push(format!("{}: {err}", link.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn touch(root: &Path, rel: &str, age_secs: u64) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, rel).unwrap();
        let t = SystemTime::now() - Duration::from_secs(age_secs);
        fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(t)
            .unwrap();
        p
    }

    fn cfg(tmp: &TempDir, sources: &[&str]) -> Config {
        Config {
            target: tmp.path().join("Recent").to_string_lossy().into_owned(),
            sources: sources
                .iter()
                .map(|s| tmp.path().join(s).to_string_lossy().into_owned())
                .collect(),
            include: vec![],
            exclude: vec!["**/node_modules/**".into(), "*.tmp".into()],
            max_files: 10,
            ..Config::default()
        }
    }

    fn names(planned: &[Planned]) -> Vec<String> {
        planned.iter().map(|p| p.name.clone()).collect()
    }

    #[test]
    fn newest_first_across_sources_with_excludes() {
        let tmp = TempDir::new().unwrap();
        touch(tmp.path(), "a/old.txt", 300);
        touch(tmp.path(), "b/new.txt", 10);
        touch(tmp.path(), "a/sub/mid.txt", 100);
        touch(tmp.path(), "a/node_modules/x/dep.js", 1);
        touch(tmp.path(), "a/skip.tmp", 1);
        touch(tmp.path(), "a/.hidden", 1);
        let planned = preview(&cfg(&tmp, &["a", "b"])).unwrap();
        assert_eq!(names(&planned), ["new.txt", "mid.txt", "old.txt"]);
    }

    #[test]
    fn max_files_age_depth_and_include() {
        let tmp = TempDir::new().unwrap();
        touch(tmp.path(), "a/1.pdf", 10);
        touch(tmp.path(), "a/2.txt", 20);
        touch(tmp.path(), "a/deep/3.pdf", 30);
        touch(tmp.path(), "a/4.pdf", 3 * 86_400);
        let mut c = cfg(&tmp, &["a"]);
        c.include = vec!["*.pdf".into()];
        assert_eq!(names(&preview(&c).unwrap()), ["1.pdf", "3.pdf", "4.pdf"]);
        c.max_age_days = 1;
        assert_eq!(names(&preview(&c).unwrap()), ["1.pdf", "3.pdf"]);
        c.max_depth = 1;
        assert_eq!(names(&preview(&c).unwrap()), ["1.pdf"]);
        c.max_depth = 0;
        c.max_files = 1;
        assert_eq!(names(&preview(&c).unwrap()), ["1.pdf"]);
    }

    #[test]
    fn path_patterns() {
        let tmp = TempDir::new().unwrap();
        touch(tmp.path(), "code/p1/exports/a.csv", 10);
        touch(tmp.path(), "code/p2/exports/b.csv", 20);
        touch(tmp.path(), "code/p2/src/c.rs", 5);
        let mut c = cfg(&tmp, &["code"]);
        c.include = vec![format!("{}/code/*/exports/**", tmp.path().display())];
        assert_eq!(names(&preview(&c).unwrap()), ["a.csv", "b.csv"]);
    }

    #[test]
    fn duplicate_names_get_parent_suffix() {
        let tmp = TempDir::new().unwrap();
        touch(tmp.path(), "a/x/report.pdf", 10);
        touch(tmp.path(), "a/y/report.pdf", 20);
        touch(tmp.path(), "a/z/x/report.pdf", 30);
        let planned = preview(&cfg(&tmp, &["a"])).unwrap();
        assert_eq!(
            names(&planned),
            ["report.pdf", "report (y).pdf", "report (x).pdf"]
        );
        let planned = plan(
            vec![Entry {
                path: tmp.path().join("a/x/report.pdf"),
                time: SystemTime::now(),
            }],
            &HashSet::from(["report.pdf".into(), "report (x).pdf".into()]),
        );
        assert_eq!(names(&planned), ["report (x 2).pdf"]);
    }

    #[test]
    fn sync_creates_updates_and_never_deletes_real_files() {
        let tmp = TempDir::new().unwrap();
        let a = touch(tmp.path(), "a/one.txt", 10);
        touch(tmp.path(), "a/two.txt", 20);
        let mut c = cfg(&tmp, &["a"]);
        let target = c.target_path();
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("mine.txt"), "keep").unwrap();
        std::os::unix::fs::symlink("/nonexistent", target.join("stale")).unwrap();

        let r = sync(&c).unwrap();
        assert_eq!((r.linked, r.kept, r.removed), (2, 0, 1), "{:?}", r.errors);
        assert_eq!(fs::read_link(target.join("one.txt")).unwrap(), a);
        assert!(target.join("mine.txt").is_file());
        let link_mtime = fs::symlink_metadata(target.join("one.txt"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(link_mtime, fs::metadata(&a).unwrap().modified().unwrap());

        c.max_files = 1;
        let r = sync(&c).unwrap();
        assert_eq!((r.linked, r.kept, r.removed), (0, 1, 1));
        assert!(!target.join("two.txt").exists());
        assert!(r.errors.is_empty());
    }

    #[test]
    fn link_sources_adds_folder_links() {
        let tmp = TempDir::new().unwrap();
        touch(tmp.path(), "a/one.txt", 10);
        touch(tmp.path(), "x/a/a", 20);
        let mut c = cfg(&tmp, &["a", "x/a"]);
        c.link_sources = true;
        let target = c.target_path();
        assert_eq!(
            names(&preview(&c).unwrap()),
            ["a", "a (x)", "one.txt", "a (a)"]
        );

        let r = sync(&c).unwrap();
        assert_eq!((r.linked, r.kept, r.removed), (4, 0, 0), "{:?}", r.errors);
        assert_eq!(
            fs::read_link(target.join("a")).unwrap(),
            tmp.path().join("a")
        );
        assert_eq!(
            fs::read_link(target.join("a (x)")).unwrap(),
            tmp.path().join("x/a")
        );
        assert!(target.join("a/one.txt").is_file());

        c.link_sources = false;
        let r = sync(&c).unwrap();
        assert_eq!((r.linked, r.kept, r.removed), (1, 1, 3), "{:?}", r.errors);
        assert!(tmp.path().join("a/one.txt").is_file());
        assert_eq!(names(&preview(&c).unwrap()), ["one.txt", "a"]);
    }

    #[test]
    fn target_inside_source_is_skipped() {
        let tmp = TempDir::new().unwrap();
        touch(tmp.path(), "f.txt", 10);
        let mut c = cfg(&tmp, &[""]);
        c.sources = vec![tmp.path().to_string_lossy().into_owned()];
        fs::create_dir_all(c.target_path()).unwrap();
        fs::write(c.target_path().join("real.txt"), "x").unwrap();
        sync(&c).unwrap();
        let r = sync(&c).unwrap();
        assert_eq!((r.linked, r.kept, r.removed), (0, 1, 0));
    }
}
