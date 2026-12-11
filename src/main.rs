mod config;
mod finder;
mod launchd;
#[cfg(feature = "screenshot")]
mod screenshot;
mod sync;
mod ui;

use config::Config;

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("sync") => run_sync(),
        Some("install") => launchd::install(&Config::load()?),
        Some("uninstall") => launchd::uninstall(),
        #[cfg(feature = "screenshot")]
        Some("screenshot") => screenshot::run(std::path::Path::new("docs")),
        Some(other) => anyhow::bail!("unknown command: {other} (use sync, install, uninstall)"),
        None => {
            ui::run();
            Ok(())
        }
    }
}

fn run_sync() -> anyhow::Result<()> {
    let cfg = Config::load()?;
    let r = sync::sync(&cfg)?;
    println!(
        "{} freshly: {} linked, {} kept, {} removed, {} errors",
        timestamp(),
        r.linked,
        r.kept,
        r.removed,
        r.errors.len()
    );
    for e in &r.errors {
        eprintln!("  {e}");
    }
    Ok(())
}

fn timestamp() -> String {
    std::process::Command::new("date")
        .arg("+%F %T")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}
