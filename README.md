<p align="center"><img src="assets/icons/128x128@2x.png" width="128" height="128" alt="Freshly icon"></p>

<h1 align="center">Freshly</h1>

macOS app that keeps a folder (default `~/Recent`) filled with symlinks to the newest files from several source folders, filtered by path patterns. Works in every Open/Save dialog, unlike Smart Folders.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
  <img alt="Freshly settings window with a live preview of the newest files" src="docs/screenshot.png">
</picture>

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/unlocomqx/freshly/main/install.sh | bash
```

This installs `Freshly.app` to `/Applications` (or `~/Applications`) and opens it. Run the same command again to update. Works on Apple Silicon and Intel Macs.

### Manual install

1. Download [Freshly.dmg](https://github.com/unlocomqx/freshly/releases/latest/download/Freshly.dmg), open it and drag Freshly to Applications.
2. The app isn't notarized, so macOS blocks the first launch. Try to open it, then go to System Settings → Privacy & Security and click **Open Anyway**. Or run `xattr -dr com.apple.quarantine /Applications/Freshly.app`.

### First setup

1. Add your source folders and patterns, then click **Save & sync**.
2. Click **Install background job** to keep the folder up to date.
3. Grant Freshly **Full Disk Access** (System Settings → Privacy & Security → Full Disk Access → +, pick Freshly.app) so the background job can read `~/Downloads`, `~/Documents` and `~/Desktop`.
4. Drag `~/Recent` to the Finder sidebar.

### Uninstall

```sh
/Applications/Freshly.app/Contents/MacOS/freshly uninstall
rm -rf /Applications/Freshly.app ~/.config/freshly ~/Library/Logs/freshly.log
```

Then delete `~/Recent` if you don't need it (it only holds links).

## Usage

- `freshly`: settings window with live preview
- `freshly sync`: rebuild the links once (used by launchd)
- `freshly install` / `freshly uninstall`: add/remove the background job

The binary lives at `/Applications/Freshly.app/Contents/MacOS/freshly`. Config: `~/.config/freshly/config.toml`. Log: `~/Library/Logs/freshly.log`.

## Rules

- Patterns containing `/` match the full path (`~` allowed); others match the file name only.
- Empty include list = include everything. `0` = no limit for max files/age/depth.
- Only symlinks in the target folder are ever removed; real files there are left alone.
- Name clashes become `name (parent).ext`.
- `WatchPaths` only notices changes at the top level of each source folder, so the interval stays on as a fallback.

## Build from source

```sh
cargo install cargo-bundle
cargo bundle --release
cp -R target/release/bundle/osx/Freshly.app /Applications/
```

Install the background job from the app inside `/Applications`, since the job points at the running binary's path.

Regenerate the README screenshots (rendered off-screen with demo files):

```sh
cargo run --features screenshot -- screenshot
```

## Releasing

Bump `version` in `Cargo.toml`, then push a `v*` tag (e.g. `git tag v0.1.0 && git push --tags`). The release workflow builds a universal, ad-hoc signed `Freshly.app` and attaches `Freshly.dmg` (manual install) and `Freshly-macos.zip` (install script) to a GitHub release.
