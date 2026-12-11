use crate::config::{Config, Refresh, home};
use anyhow::{Context as _, Result, bail};
use std::path::PathBuf;
use std::process::Command;

pub const LABEL: &str = "com.freshly.sync";

pub fn plist_path() -> PathBuf {
    home().join(format!("Library/LaunchAgents/{LABEL}.plist"))
}

pub fn log_path() -> PathBuf {
    home().join("Library/Logs/freshly.log")
}

fn domain() -> String {
    let uid = Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    format!("gui/{uid}")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn string(s: &str) -> String {
    format!("<string>{}</string>", esc(s))
}

pub fn render(cfg: &Config, exe: &str) -> String {
    let log = log_path().to_string_lossy().into_owned();
    let mut body = format!(
        "\t<key>Label</key>\n\t{}\n\
         \t<key>ProgramArguments</key>\n\t<array>\n\t\t{}\n\t\t{}\n\t</array>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         \t<key>StartInterval</key>\n\t<integer>{}</integer>\n\
         \t<key>StandardOutPath</key>\n\t{}\n\
         \t<key>StandardErrorPath</key>\n\t{}\n",
        string(LABEL),
        string(exe),
        string("sync"),
        cfg.interval_secs.max(60),
        string(&log),
        string(&log),
    );
    if cfg.refresh == Refresh::Watch {
        body.push_str("\t<key>WatchPaths</key>\n\t<array>\n");
        for dir in cfg.source_dirs() {
            body.push_str(&format!("\t\t{}\n", string(&dir.to_string_lossy())));
        }
        body.push_str("\t</array>\n\t<key>ThrottleInterval</key>\n\t<integer>10</integer>\n");
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n{body}</dict>\n</plist>\n"
    )
}

pub fn is_installed() -> bool {
    plist_path().exists()
}

fn bootout() {
    let _ = Command::new("launchctl")
        .args(["bootout", &format!("{}/{LABEL}", domain())])
        .output();
}

pub fn install(cfg: &Config) -> Result<()> {
    let exe = std::env::current_exe().context("locating executable")?;
    let path = plist_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if let Some(dir) = log_path().parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, render(cfg, &exe.to_string_lossy()))
        .with_context(|| format!("writing {}", path.display()))?;
    bootout();
    let out = Command::new("launchctl")
        .args(["bootstrap", &domain()])
        .arg(&path)
        .output()
        .context("running launchctl")?;
    if !out.status.success() {
        bail!(
            "launchctl bootstrap failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

pub fn uninstall() -> Result<()> {
    bootout();
    let path = plist_path();
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_watch_paths_only_in_watch_mode() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut cfg = Config {
            sources: vec![tmp.path().to_string_lossy().into_owned()],
            interval_secs: 120,
            ..Config::default()
        };
        let xml = render(&cfg, "/Applications/Freshly & Co.app/x");
        assert!(xml.contains("<integer>120</integer>"));
        assert!(xml.contains("Freshly &amp; Co.app"));
        assert!(!xml.contains("WatchPaths"));
        cfg.refresh = Refresh::Watch;
        let xml = render(&cfg, "/x");
        assert!(xml.contains("WatchPaths"));
        assert!(xml.contains(&tmp.path().to_string_lossy().into_owned()));
    }
}
