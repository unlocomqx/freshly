# Freshly

macOS app that keeps a folder (default `~/Recent`) filled with symlinks to the newest files from several source folders, filtered by path patterns. Works in every Open/Save dialog, unlike Smart Folders.

## Usage

- `freshly`: settings window with live preview
- `freshly sync`: rebuild the links once (used by launchd)
- `freshly install` / `freshly uninstall`: add/remove the background job

Config: `~/.config/freshly/config.toml`. Log: `~/Library/Logs/freshly.log`.

## Rules

- Patterns containing `/` match the full path (`~` allowed); others match the file name only.
- Empty include list = include everything. `0` = no limit for max files/age/depth.
- Only symlinks in the target folder are ever removed; real files there are left alone.
- Name clashes become `name (parent).ext`.

## Build

```sh
cargo install cargo-bundle
cargo bundle --release
cp -R target/release/bundle/osx/Freshly.app /Applications/
```

Install the background job from the app inside `/Applications`, since the job points at the running binary's path.

## Notes

- Grant Freshly **Full Disk Access** (System Settings → Privacy & Security) so the launchd job can read `~/Downloads`, `~/Documents` and `~/Desktop`.
- `WatchPaths` only notices changes at the top level of each source folder, so the interval stays on as a fallback.

## Releases

Push a `v*` tag (e.g. `git tag v0.1.0 && git push --tags`) to build `Freshly.app` and attach it to a GitHub release. The app is unsigned: on first launch, right-click → Open, or run `xattr -dr com.apple.quarantine /Applications/Freshly.app`.
