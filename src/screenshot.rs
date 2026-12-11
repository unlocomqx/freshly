use crate::config::Config;
use crate::ui::{Freshly, HEIGHT, WIDTH};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const FILES: &[(&str, u64)] = &[
    ("Downloads/invoice-2026-12.pdf", 60),
    ("Downloads/Screenshot 2026-12-11 at 16.42.png", 300),
    ("code/shop/exports/orders.csv", 900),
    ("Documents/notes/meeting.md", 3_600),
    ("Downloads/design-v3.fig", 7_200),
    ("code/blog/exports/posts.json", 14_400),
    ("Documents/contracts/nda.pdf", 86_400),
    ("Downloads/photo.heic", 2 * 86_400),
    ("code/shop/exports/customers.csv", 3 * 86_400),
    ("Documents/notes/ideas.md", 4 * 86_400),
    ("Downloads/report.docx", 5 * 86_400),
    ("code/shop/node_modules/lib/index.js", 10),
    ("Downloads/setup.tmp", 10),
];

fn demo_home() -> PathBuf {
    let home = std::env::temp_dir().join(format!("freshly-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for (rel, age) in FILES {
        let p = home.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, rel).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(*age))
            .unwrap();
    }
    home
}

fn ready<T: 'static>(task: Task<T>) -> T {
    use std::future::Future as _;
    let mut task = std::pin::pin!(task);
    match task
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("window not opened"),
    }
}

fn capture(mode: ThemeMode, out: &Path) {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(gpui_kit::assets::Assets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::change(mode, None, cx));
    let opening = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(WIDTH), px(HEIGHT)),
                })),
                focus: false,
                show: false,
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Freshly::new(window, cx)),
        )
    });
    cx.run_until_parked();
    let (handle, _) = ready(opening).unwrap();
    cx.simulate_window_scale_factor_change(handle, 2.0);
    cx.advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
    let image = cx.capture_screenshot(handle).unwrap();
    image.save(out).unwrap();
    println!("saved {}", out.display());
}

/// Renders the window with demo files to `<dir>/screenshot{,-dark}.png`.
pub fn run(dir: &Path) -> anyhow::Result<()> {
    let home = demo_home();
    unsafe { std::env::set_var("HOME", &home) };
    Config {
        sources: vec![
            "~/Downloads".into(),
            "~/Documents".into(),
            "~/code/shop/exports".into(),
        ],
        ..Config::default()
    }
    .save()?;
    std::fs::create_dir_all(dir)?;
    capture(ThemeMode::Light, &dir.join("screenshot.png"));
    capture(ThemeMode::Dark, &dir.join("screenshot-dark.png"));
    std::fs::remove_dir_all(&home)?;
    Ok(())
}
