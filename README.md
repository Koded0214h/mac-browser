# Browser

A lightweight developer browser built on Servo. See [PRD.md](PRD.md) for the product spec and [stages.md](stages.md) for the build plan.

## Build (macOS Intel)

Prerequisites:
- Xcode Command Line Tools (`xcode-select --install`)
- Rust stable (`rustup`)
- Homebrew, `cmake`, `ninja`, `python3`

```sh
cargo build --release          # first build compiles Servo + SpiderMonkey: expect a long wait
cargo run --release -- https://servo.org
cargo test
```

Servo comes in as the published `servo` crate. We don't vendor the Servo tree.

If dependency resolution fails with `failed to select a version` for a crate that does exist on crates.io, your local index cache is stale. Run `cargo info <crate>@<version>` for the crate it names, then retry.

## Run as an app

`scripts/bundle.sh` builds `target/release/Browser.app` (name and icon in the menu bar and Dock). Open it with `open target/release/Browser.app`, or drag it into /Applications.

`scripts/bundle.sh --universal` builds one app that runs natively on both Intel and Apple Silicon Macs (first run `rustup target add aarch64-apple-darwin`, or `x86_64-apple-darwin` on an Apple Silicon Mac). The other architecture's first build compiles all of Servo again, so it takes a while.

To copy the app to another Mac, zip it with `ditto -c -k --keepParent Browser.app Browser.zip`. The app is only ad-hoc signed, so on the other Mac macOS may refuse to open it at first: right-click it and choose Open, or run `xattr -dr com.apple.quarantine Browser.app`.

## Shortcuts

| Shortcut | Action |
|---|---|
| Cmd+L | Focus the address bar (arrow keys pick a suggestion) |
| Cmd+T / Cmd+Shift+T | New tab / reopen closed tab |
| Cmd+W / Cmd+Q | Close tab / quit |
| Cmd+1…8, Cmd+9 | Go to tab / last tab |
| Ctrl+Tab, Cmd+Shift+[ ] | Next / previous tab |
| Cmd+[ / Cmd+] | Back / forward |
| Cmd+R, Esc | Reload, stop |
| Cmd+= / Cmd+- / Cmd+0 | Zoom in / out / reset |
| Cmd+D | Bookmark the page (or remove the bookmark) |
| Cmd+, | Settings |
| Cmd+Opt+I / Cmd+Opt+J | DevTools / DevTools console |

Your profile (history, bookmarks, settings, last session) lives in `~/Library/Application Support/Browser/browser.db`.

Without a URL argument the browser follows the startup setting (by default it reopens last session's tabs). A URL argument opens just that page. It can be a URL, a bare host (`example.com`, `localhost:3000`), an absolute file path, or search text.

Logs: `RUST_LOG=browser=debug cargo run --release`.
