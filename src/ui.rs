use crate::config::{Config, Refresh, SortBy};
use crate::{finder, launchd, sync};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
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

pub(crate) const WIDTH: f32 = 1040.;
pub(crate) const HEIGHT: f32 = 760.;

const SECTIONS: [&str; 4] = ["Folders", "Filters", "Limits", "Schedule"];

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct UiState {
    #[serde(default)]
    collapsed: Vec<String>,
}

fn ui_state_path() -> std::path::PathBuf {
    crate::config::config_path().with_file_name("ui.toml")
}

fn load_collapsed() -> [bool; 4] {
    let state: Option<UiState> = std::fs::read_to_string(ui_state_path())
        .ok()
        .and_then(|t| toml::from_str(&t).ok());
    match state {
        Some(state) => SECTIONS.map(|name| state.collapsed.iter().any(|c| c == name)),
        None => SECTIONS.map(|name| name != "Folders"),
    }
}

fn save_collapsed(collapsed: &[bool; 4]) {
    let state = UiState {
        collapsed: SECTIONS
            .iter()
            .zip(collapsed)
            .filter(|(_, c)| **c)
            .map(|(name, _)| name.to_string())
            .collect(),
    };
    let path = ui_state_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = toml::to_string(&state) {
        let _ = std::fs::write(path, text);
    }
}

struct Status {
    text: String,
    error: bool,
}

pub(crate) struct Freshly {
    target: Entity<InputState>,
    sources: Entity<TextareaState>,
    include: Entity<TextareaState>,
    exclude: Entity<TextareaState>,
    max_files: Entity<InputState>,
    max_age_days: Entity<InputState>,
    max_depth: Entity<InputState>,
    interval_secs: Entity<InputState>,
    include_hidden: bool,
    link_sources: bool,
    sort_by: SortBy,
    refresh: Refresh,
    preview: Result<Vec<sync::Planned>, String>,
    status: Option<Status>,
    installed: bool,
    syncing: bool,
    collapsed: [bool; 4],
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
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let area = |value: String,
                    placeholder: &'static str,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 6)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };

        let target = input(cfg.target.clone(), window, cx);
        let sources = area(lines(&cfg.sources), "~/Downloads\n~/Documents", window, cx);
        let include = area(lines(&cfg.include), "Empty = everything\n*.pdf", window, cx);
        let exclude = area(lines(&cfg.exclude), "**/node_modules/**\n*.tmp", window, cx);
        let max_files = input(cfg.max_files.to_string(), window, cx);
        let max_age_days = input(cfg.max_age_days.to_string(), window, cx);
        let max_depth = input(cfg.max_depth.to_string(), window, cx);
        let interval_secs = input(cfg.interval_secs.to_string(), window, cx);

        let mut subs = Vec::new();
        for state in [
            &target,
            &max_files,
            &max_age_days,
            &max_depth,
            &interval_secs,
        ] {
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
            link_sources: cfg.link_sources,
            sort_by: cfg.sort_by,
            refresh: cfg.refresh,
            preview: Ok(vec![]),
            status,
            installed: launchd::is_installed(),
            syncing: false,
            collapsed: load_collapsed(),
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
            link_sources: self.link_sources,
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
        self.syncing = true;
        cx.notify();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = cx.background_spawn(async move { sync::sync(&cfg) }).await;
            let _ = this.update(cx, |this, cx| {
                this.syncing = false;
                match result {
                    Ok(r) => {
                        let mut text = format!(
                            "Synced {} files: {} new, {} removed",
                            r.linked + r.kept,
                            r.linked,
                            r.removed
                        );
                        if let Some(first) = r.errors.first() {
                            text.push_str(&format!(
                                " · {} errors (first: {first})",
                                r.errors.len()
                            ));
                        }
                        this.set_status(text, !r.errors.is_empty(), cx);
                        this.schedule_preview(cx);
                    }
                    Err(err) => this.set_status(format!("{err:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    /// Creates a missing target folder and has Finder sort it by date.
    fn prepare_target(&self, cfg: &Config, cx: &mut Context<Self>) {
        let target = cfg.target_path();
        if target.exists() || std::fs::create_dir_all(&target).is_err() {
            return;
        }
        cx.background_spawn(async move {
            if let Err(err) = finder::sort_by_date(&target) {
                eprintln!("finder sort: {err:#}");
            }
        })
        .detach();
    }

    fn open_target(&mut self, cx: &mut Context<Self>) {
        let path = self.config(cx).target_path();
        if path.is_dir() {
            cx.open_with_system(&path);
        } else {
            self.set_status("The folder doesn't exist yet. Sync first.", true, cx);
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let cfg = self.config(cx);
        self.prepare_target(&cfg, cx);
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
            self.prepare_target(&cfg, cx);
            cfg.save().and_then(|()| launchd::install(&cfg))
        };
        self.installed = launchd::is_installed();
        match result {
            Ok(()) if self.installed => self.set_status("Background job installed", false, cx),
            Ok(()) => self.set_status("Background job removed", false, cx),
            Err(err) => self.set_status(format!("{err:#}"), true, cx),
        }
    }

    fn choose_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.first() else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.target
                    .update(cx, |s, cx| s.set_value(tilde(path), window, cx));
                this.schedule_preview(cx);
            });
        })
        .detach();
    }

    fn add_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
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

fn tilde(path: &std::path::Path) -> String {
    match path.strip_prefix(crate::config::home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn ago(time: std::time::SystemTime) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(time)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    match secs {
        0..60 => "just now".into(),
        60..3_600 => format!("{}m ago", secs / 60),
        3_600..86_400 => format!("{}h ago", secs / 3_600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn field(text: &'static str, cx: &App) -> Div {
    v_flex().gap_1p5().child(label(text, cx))
}

fn hint(text: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

impl Freshly {
    fn section(&self, ix: usize, icon: IconName, body: Div, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let collapsed = self.collapsed[ix];
        v_flex()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .id(("section", ix))
                    .gap_2()
                    .p_4()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .child(Icon::new(icon).small().text_color(theme.muted_foreground))
                    .child(div().flex_1().child(SECTIONS[ix]))
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .small()
                        .text_color(theme.muted_foreground),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.collapsed[ix] = !this.collapsed[ix];
                        save_collapsed(&this.collapsed);
                        cx.notify();
                    })),
            )
            .when(!collapsed, |el| el.child(body.gap_3().px_4().pb_4()))
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sort_ix = match self.sort_by {
            SortBy::Modified => 0,
            SortBy::Created => 1,
        };
        let cfg = self.config(cx);
        let missing = cfg.missing_sources();
        let refresh_ix = match self.refresh {
            Refresh::Interval => 0,
            Refresh::Watch => 1,
        };
        v_flex()
            .p_4()
            .gap_4()
            .child(
                self.section(
                    0,
                    IconName::FolderOpen,
                    v_flex()
                        .child(
                            field("Link files into", cx).child(
                                Input::new(&self.target).small().suffix(
                                    h_flex()
                                        .child(
                                            Button::new("choose-target")
                                                .xsmall()
                                                .ghost()
                                                .label("Choose…")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.choose_target(window, cx)
                                                })),
                                        )
                                        .child(
                                            Button::new("open-target")
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::ExternalLink)
                                                .tooltip("Open in Finder")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_target(cx)
                                                })),
                                        ),
                                ),
                            ),
                        )
                        .child(
                            field("Watch these folders", cx)
                                .child(Textarea::new(&self.sources))
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .child(hint("One per line.", cx))
                                        .child(
                                            Button::new("add-folder")
                                                .xsmall()
                                                .ghost()
                                                .icon(IconName::Plus)
                                                .label("Add folder")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.add_folders(window, cx)
                                                })),
                                        ),
                                )
                                .when(!missing.is_empty(), |f| {
                                    f.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().danger)
                                            .child(format!("Not a folder: {}", missing.join(", "))),
                                    )
                                }),
                        )
                        .child(
                            Checkbox::new("link-sources")
                                .small()
                                .label("Also link each folder itself")
                                .checked(self.link_sources)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.link_sources = *checked;
                                    this.schedule_preview(cx);
                                })),
                        ),
                    cx,
                ),
            )
            .child(
                self.section(
                    1,
                    IconName::Search,
                    v_flex()
                        .child(field("Include only", cx).child(Textarea::new(&self.include)))
                        .child(field("Exclude", cx).child(Textarea::new(&self.exclude)))
                        .child(hint(
                            "Patterns with / match the full path, others match the file name.",
                            cx,
                        ))
                        .child(
                            Checkbox::new("hidden")
                                .small()
                                .label("Include hidden files")
                                .checked(self.include_hidden)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.include_hidden = *checked;
                                    this.schedule_preview(cx);
                                })),
                        ),
                    cx,
                ),
            )
            .child(
                self.section(
                    2,
                    IconName::File,
                    v_flex()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    field("Max files", cx)
                                        .flex_1()
                                        .child(Input::new(&self.max_files).small()),
                                )
                                .child(
                                    field("Max age (days)", cx)
                                        .flex_1()
                                        .child(Input::new(&self.max_age_days).small()),
                                )
                                .child(
                                    field("Folder depth", cx)
                                        .flex_1()
                                        .child(Input::new(&self.max_depth).small()),
                                ),
                        )
                        .child(hint("0 means no limit.", cx))
                        .child(
                            field("Newest by", cx).child(
                                RadioGroup::horizontal("sort")
                                    .selected_index(Some(sort_ix))
                                    .children([
                                        Radio::new("modified").label("Date modified"),
                                        Radio::new("created").label("Date created"),
                                    ])
                                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                        this.sort_by = if *ix == 0 {
                                            SortBy::Modified
                                        } else {
                                            SortBy::Created
                                        };
                                        this.schedule_preview(cx);
                                    })),
                            ),
                        ),
                    cx,
                ),
            )
            .child(
                self.section(
                    3,
                    IconName::RefreshCw,
                    v_flex()
                        .child(
                            RadioGroup::vertical("refresh")
                                .selected_index(Some(refresh_ix))
                                .children([
                                    Radio::new("interval").label("On a timer"),
                                    Radio::new("watch")
                                        .label("When top-level files change, plus the timer"),
                                ])
                                .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                    this.refresh = if *ix == 0 {
                                        Refresh::Interval
                                    } else {
                                        Refresh::Watch
                                    };
                                    cx.notify();
                                })),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .child("Every")
                                .child(
                                    div()
                                        .w(px(72.))
                                        .child(Input::new(&self.interval_secs).small()),
                                )
                                .child("seconds"),
                        ),
                    cx,
                ),
            )
    }

    fn render_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let empty = |icon: IconName, text: String, color: Hsla| {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .text_sm()
                .text_color(color)
                .child(Icon::new(icon).large())
                .child(text)
                .into_any_element()
        };
        let body = match &self.preview {
            Err(err) => empty(IconName::CircleAlert, err.clone(), theme.danger),
            Ok(items) if items.is_empty() => empty(
                IconName::Folder,
                "No files match these settings".into(),
                theme.muted_foreground,
            ),
            Ok(items) => v_flex()
                .children(items.iter().enumerate().map(|(ix, p)| {
                    h_flex()
                        .gap_3()
                        .px_3()
                        .py_1p5()
                        .when(ix % 2 == 1, |row| row.bg(theme.list_even))
                        .child(
                            Icon::new(if p.entry.path.is_dir() {
                                IconName::Folder
                            } else {
                                IconName::FileText
                            })
                            .small()
                            .text_color(theme.muted_foreground),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().truncate().child(p.name.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(theme.muted_foreground)
                                        .child(
                                            p.entry.path.parent().map(tilde).unwrap_or_default(),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(ago(p.entry.time)),
                        )
                }))
                .into_any_element(),
        };
        let count = self.preview.as_ref().map(|v| v.len()).unwrap_or(0);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .p_4()
            .pl_0()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Preview"),
                    )
                    .child(
                        div()
                            .px_2()
                            .rounded_full()
                            .bg(theme.secondary)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{count} files")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .child(div().size_full().overflow_y_scrollbar().child(body)),
            )
    }
}

impl Render for Freshly {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let target = self.target.read(cx).value().trim().to_string();
        let (dot, job) = if self.installed {
            (theme.success, "Background job on")
        } else {
            (theme.muted_foreground, "Background job off")
        };

        let header = h_flex()
            .justify_between()
            .px_5()
            .py_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("Freshly"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("Your newest files, linked in {target}")),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(div().size_2().rounded_full().bg(dot))
                    .child(job),
            );

        let status = match &self.status {
            Some(s) => h_flex()
                .gap_2()
                .min_w_0()
                .text_sm()
                .text_color(if s.error {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .child(
                    Icon::new(if s.error {
                        IconName::CircleAlert
                    } else {
                        IconName::CircleCheck
                    })
                    .small()
                    .text_color(if s.error {
                        theme.danger
                    } else {
                        theme.success
                    }),
                )
                .child(div().truncate().child(s.text.clone())),
            None => h_flex().text_sm().text_color(theme.muted_foreground).child(
                "Preview updates as you type. Your folder changes only when you click Save.",
            ),
        };

        let footer = h_flex()
            .justify_between()
            .gap_4()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(div().flex_1().min_w_0().child(status))
            .child(
                h_flex()
                    .gap_2()
                    .flex_none()
                    .child(
                        Button::new("open")
                            .small()
                            .ghost()
                            .icon(IconName::ExternalLink)
                            .label("Open folder")
                            .on_click(cx.listener(|this, _, _, cx| this.open_target(cx))),
                    )
                    .child(
                        Button::new("job")
                            .small()
                            .outline()
                            .label(if self.installed {
                                "Stop background job"
                            } else {
                                "Start background job"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_job(cx))),
                    )
                    .child(
                        Button::new("sync")
                            .small()
                            .outline()
                            .icon(IconName::RefreshCw)
                            .label("Sync now")
                            .loading(self.syncing)
                            .on_click(cx.listener(|this, _, _, cx| this.run_sync(cx))),
                    )
                    .child(
                        Button::new("save")
                            .small()
                            .primary()
                            .label("Save")
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            );

        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(header)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(
                        div()
                            .id("settings")
                            .w(px(420.))
                            .flex_none()
                            .h_full()
                            .overflow_y_scroll()
                            .child(self.render_settings(cx)),
                    )
                    .child(self.render_preview(cx)),
            )
            .child(footer)
    }
}

pub fn run() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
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
