use crate::config::{Config, Refresh, SortBy};
use crate::{launchd, sync};
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

struct Status {
    text: String,
    error: bool,
}

struct Freshly {
    target: Entity<InputState>,
    sources: Entity<TextareaState>,
    include: Entity<TextareaState>,
    exclude: Entity<TextareaState>,
    max_files: Entity<InputState>,
    max_age_days: Entity<InputState>,
    max_depth: Entity<InputState>,
    interval_secs: Entity<InputState>,
    include_hidden: bool,
    sort_by: SortBy,
    refresh: Refresh,
    preview: Result<Vec<sync::Planned>, String>,
    status: Option<Status>,
    installed: bool,
    preview_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

fn lines(v: &[String]) -> String {
    v.join("\n")
}

fn split_lines(s: &str) -> Vec<String> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

impl Freshly {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (cfg, status) = match Config::load() {
            Ok(cfg) => (cfg, None),
            Err(err) => (
                Config::default(),
                Some(Status {
                    text: format!("{err:#}"),
                    error: true,
                }),
            ),
        };

        let input = |value: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let area = |value: String, placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(4)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };

        let target = input(cfg.target.clone(), window, cx);
        let sources = area(lines(&cfg.sources), "~/Downloads\n~/code/*/exports", window, cx);
        let include = area(lines(&cfg.include), "Empty = everything\n*.pdf", window, cx);
        let exclude = area(lines(&cfg.exclude), "**/node_modules/**\n*.tmp", window, cx);
        let max_files = input(cfg.max_files.to_string(), window, cx);
        let max_age_days = input(cfg.max_age_days.to_string(), window, cx);
        let max_depth = input(cfg.max_depth.to_string(), window, cx);
        let interval_secs = input(cfg.interval_secs.to_string(), window, cx);

        let mut subs = Vec::new();
        for state in [&target, &max_files, &max_age_days, &max_depth, &interval_secs] {
            subs.push(cx.subscribe(state, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.schedule_preview(cx);
                }
            }));
        }
        for state in [&sources, &include, &exclude] {
            subs.push(cx.subscribe(state, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.schedule_preview(cx);
                }
            }));
        }

        let mut this = Self {
            target,
            sources,
            include,
            exclude,
            max_files,
            max_age_days,
            max_depth,
            interval_secs,
            include_hidden: cfg.include_hidden,
            sort_by: cfg.sort_by,
            refresh: cfg.refresh,
            preview: Ok(vec![]),
            status,
            installed: launchd::is_installed(),
            preview_task: Task::ready(()),
            _subscriptions: subs,
        };
        this.schedule_preview(cx);
        this
    }

    fn config(&self, cx: &App) -> Config {
        let num = |s: &Entity<InputState>| s.read(cx).value().trim().parse().unwrap_or(0);
        Config {
            target: self.target.read(cx).value().trim().to_string(),
            sources: split_lines(&self.sources.read(cx).value()),
            include: split_lines(&self.include.read(cx).value()),
            exclude: split_lines(&self.exclude.read(cx).value()),
            max_files: num(&self.max_files) as usize,
            max_age_days: num(&self.max_age_days) as u32,
            max_depth: num(&self.max_depth) as usize,
            interval_secs: num(&self.interval_secs).max(60) as u32,
            include_hidden: self.include_hidden,
            sort_by: self.sort_by,
            refresh: self.refresh,
        }
    }

    fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        let cfg = self.config(cx);
        self.preview_task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let result = cx
                .background_spawn(async move { sync::preview(&cfg).map_err(|e| format!("{e:#}")) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.preview = result;
                cx.notify();
            });
        });
    }

    fn set_status(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.status = Some(Status {
            text: text.into(),
            error,
        });
        cx.notify();
    }

    fn run_sync(&mut self, cx: &mut Context<Self>) {
        let cfg = self.config(cx);
        self.set_status("Syncing…", false, cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx.background_spawn(async move { sync::sync(&cfg) }).await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(r) => {
                    let mut text = format!(
                        "Synced: {} linked, {} kept, {} removed",
                        r.linked, r.kept, r.removed
                    );
                    if let Some(first) = r.errors.first() {
                        text.push_str(&format!(" · {} errors (first: {first})", r.errors.len()));
                    }
                    this.set_status(text, !r.errors.is_empty(), cx);
                    this.schedule_preview(cx);
                }
                Err(err) => this.set_status(format!("{err:#}"), true, cx),
            });
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let cfg = self.config(cx);
        let result = cfg.save().and_then(|()| {
            if self.installed {
                launchd::install(&cfg)?;
            }
            Ok(())
        });
        match result {
            Ok(()) => self.run_sync(cx),
            Err(err) => self.set_status(format!("{err:#}"), true, cx),
        }
    }

    fn toggle_job(&mut self, cx: &mut Context<Self>) {
        let result = if self.installed {
            launchd::uninstall()
        } else {
            let cfg = self.config(cx);
            cfg.save().and_then(|()| launchd::install(&cfg))
        };
        self.installed = launchd::is_installed();
        match result {
            Ok(()) if self.installed => self.set_status("Background job installed", false, cx),
            Ok(()) => self.set_status("Background job removed", false, cx),
            Err(err) => self.set_status(format!("{err:#}"), true, cx),
        }
    }

    fn add_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let home = crate::config::home();
                let mut current = split_lines(&this.sources.read(cx).value());
                for p in paths {
                    let s = match p.strip_prefix(&home) {
                        Ok(rest) => format!("~/{}", rest.display()),
                        Err(_) => p.display().to_string(),
                    };
                    if !current.contains(&s) {
                        current.push(s);
                    }
                }
                this.sources
                    .update(cx, |s, cx| s.set_value(lines(&current), window, cx));
                this.schedule_preview(cx);
            });
        })
        .detach();
    }
}

fn field(label: &'static str, cx: &App) -> Div {
    v_flex().gap_1().child(
        div()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(label),
    )
}

impl Render for Freshly {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let preview: AnyElement = match &self.preview {
            Err(err) => div().text_color(theme.danger).child(err.clone()).into_any_element(),
            Ok(items) if items.is_empty() => div()
                .text_color(theme.muted_foreground)
                .child("No matching files")
                .into_any_element(),
            Ok(items) => v_flex()
                .children(items.iter().map(|p| {
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .child(div().flex_none().child(p.name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(
                                    p.entry
                                        .path
                                        .parent()
                                        .map(|d| d.display().to_string())
                                        .unwrap_or_default(),
                                ),
                        )
                }))
                .into_any_element(),
        };

        let count = self.preview.as_ref().map(|v| v.len()).unwrap_or(0);
        let status = self.status.as_ref().map(|s| {
            div()
                .text_sm()
                .text_color(if s.error { theme.danger } else { theme.success })
                .child(s.text.clone())
        });

        let settings = v_flex()
            .w(px(380.))
            .flex_none()
            .gap_3()
            .child(field("Target folder", cx).child(Input::new(&self.target).small()))
            .child(
                field("Source folders (one per line, globs allowed)", cx)
                    .child(Textarea::new(&self.sources))
                    .child(
                        Button::new("add-folder")
                            .small()
                            .ghost()
                            .label("Add folder…")
                            .on_click(cx.listener(|this, _, window, cx| this.add_folders(window, cx))),
                    ),
            )
            .child(field("Include patterns", cx).child(Textarea::new(&self.include)))
            .child(field("Exclude patterns", cx).child(Textarea::new(&self.exclude)))
            .child(
                h_flex()
                    .gap_2()
                    .child(field("Max files", cx).flex_1().child(Input::new(&self.max_files).small()))
                    .child(field("Max age (days)", cx).flex_1().child(Input::new(&self.max_age_days).small()))
                    .child(field("Max depth", cx).flex_1().child(Input::new(&self.max_depth).small())),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("0 = no limit. Patterns with / match the full path; others match the file name."),
            )
            .child(
                field("Sort by", cx).child(
                    RadioGroup::horizontal("sort")
                        .selected_index(Some(match self.sort_by {
                            SortBy::Modified => 0,
                            SortBy::Created => 1,
                        }))
                        .children([Radio::new("modified").label("Modified"), Radio::new("created").label("Created")])
                        .on_click(cx.listener(|this, ix: &usize, _, cx| {
                            this.sort_by = if *ix == 0 { SortBy::Modified } else { SortBy::Created };
                            this.schedule_preview(cx);
                        })),
                ),
            )
            .child(
                field("Refresh", cx).child(
                    h_flex()
                        .gap_3()
                        .child(
                            RadioGroup::horizontal("refresh")
                                .selected_index(Some(match self.refresh {
                                    Refresh::Interval => 0,
                                    Refresh::Watch => 1,
                                }))
                                .children([
                                    Radio::new("interval").label("Interval"),
                                    Radio::new("watch").label("Watch + interval"),
                                ])
                                .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                    this.refresh = if *ix == 0 { Refresh::Interval } else { Refresh::Watch };
                                    cx.notify();
                                })),
                        )
                        .child(div().w(px(80.)).child(Input::new(&self.interval_secs).small()))
                        .child(div().text_sm().child("sec")),
                ),
            )
            .child(
                Checkbox::new("hidden")
                    .label("Include hidden files")
                    .checked(self.include_hidden)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.include_hidden = *checked;
                        this.schedule_preview(cx);
                    })),
            );

        let actions = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("save")
                    .primary()
                    .small()
                    .label("Save & sync")
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .child(
                Button::new("sync")
                    .small()
                    .label("Sync now")
                    .on_click(cx.listener(|this, _, _, cx| this.run_sync(cx))),
            )
            .child(
                Button::new("job")
                    .small()
                    .when(self.installed, |b| b.danger())
                    .label(if self.installed { "Remove background job" } else { "Install background job" })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_job(cx))),
            )
            .child(
                Button::new("open")
                    .small()
                    .ghost()
                    .label("Open folder")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let path = this.config(cx).target_path();
                        if path.is_dir() {
                            cx.open_with_system(&path);
                        } else {
                            this.set_status("Target folder doesn't exist yet; sync first", true, cx);
                        }
                    })),
            );

        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_4()
                    .items_start()
                    .child(
                        div()
                            .id("settings")
                            .h_full()
                            .overflow_y_scroll()
                            .child(settings),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .gap_2()
                            .child(field("Preview", cx).child(
                                div().text_xs().text_color(theme.muted_foreground).child(format!("{count} files")),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .border_1()
                                    .border_color(theme.border)
                                    .rounded_md()
                                    .p_2()
                                    .overflow_y_scrollbar()
                                    .child(preview),
                            ),
                    ),
            )
            .child(actions)
            .children(status)
    }
}

pub fn run() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(960.), px(720.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Freshly".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Freshly::new(window, cx)),
            )
            .detach_and_log_err(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
        });
}
