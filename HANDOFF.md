# Freshly: handoff

Freshly is a macOS app built with GPUI. It keeps a folder (default `~/Recent`) filled with symlinks to the newest files from several source folders, filtered by path patterns. The settings window edits the config, and a launchd job keeps the folder up to date.

## Decisions
- Name: **Freshly**. Location: `~/code/github/freshly`.
- A settings window plus a launchd job, with **no** menu bar icon.
- Package as a `.app` bundle via `cargo-bundle` (not installed yet: `cargo install cargo-bundle`).
- Smart Folders were rejected because Spotlight queries can't filter by path.
- One binary with two modes: no argument opens the window, `freshly sync` runs without a window (used by launchd).

## Status (2026-12-11)
- Done: `config.rs`, `sync.rs` (+6 tests), `launchd.rs` (+1 test), `ui.rs`, `main.rs` (`sync`/`install`/`uninstall`/window), README, bundle metadata. `filetime` dropped for `std::fs::set_times_nofollow`.
- Window launches without errors; not visually checked yet (no screen-recording permission for screenshots).
- Todo: visual check of UI, `cargo install cargo-bundle` + `cargo bundle --release` + copy to /Applications, first real sync, install job, grant Full Disk Access.

## GPUI Kit 0.13 API notes
Source: `~/.cargo/registry/src/index.crates.io-*/{gpui-component,gpui-base,gpui-kit}-0.13.0` and `gpui-pre-0.3.16`.

- **App start:**
  ```rust
  gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
      gpui_kit::init(cx);
      gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| cx.new(|cx| View::new(window, cx)))
          .detach_and_log_err(cx);
  });
  ```
  Imports: `use gpui_kit::*; use gpui_kit::component::{button::*, input::*, checkbox::Checkbox, radio::{Radio, RadioGroup}, label::Label, *};`
- **Text input:** create with `cx.new(|cx| InputState::new(window, cx).placeholder(..).default_value(..))` and render with `Input::new(&state)` (`NumberInput::new(&state)` for numbers).
  - Read with `state.read(cx).value()`; write with `set_value(v, window, cx)`.
  - Changes fire `InputEvent::Change` (`Change | PressEnter{..} | Focus | Blur`); handle them with `cx.subscribe_in(&state, window, |this, state, ev: &InputEvent, window, cx| ..)`.
- **Multi-line fields:** `TextareaState::new(window, cx)` and `Textarea::new(&state).h(px(..))`.
- **Buttons:** `Button::new(id).primary()|.ghost()|.danger()` with `.small().label(..).icon(IconName::..).on_click(|_, window, cx| ..)`. Needs the `ButtonVariants` and `Sizable` traits in scope.
- **Checkboxes:** `Checkbox::new(id).label(..).checked(b).on_click(|&checked, window, cx| ..)`.
- **Radio groups:** `RadioGroup::horizontal(id).selected_index(Some(i)).children([Radio::new("a").label("A"), ..]).on_click(|&ix, window, cx| ..)`.
- **Layout and theme:** `h_flex()` / `v_flex()`, `.overflow_y_scrollbar()`, `cx.theme().muted_foreground` / `.danger` / `.success` / `.border`.
- **Async:** `cx.spawn(async move |this: WeakEntity<T>, cx: &mut AsyncApp| ..)`. For heavy work (sync, preview), use `cx.background_spawn`.
- **Folder picker:** `cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: None })` returns a oneshot receiver; awaiting it gives `Result<Result<Option<Vec<PathBuf>>>>`.
- **Reveal in Finder:** `cx.reveal_path(&path)`.
- If an API doesn't match these notes, grep the crate sources above. Upstream docs are at https://gpui-kit.com.
