# Build Stages

This document breaks the [PRD](PRD.md) into stages we can build and check one at a time. Each stage ends in something runnable and has exit criteria that can be tested. We don't start a stage until the previous one is done.

Target: macOS Intel (x86_64), Rust stable, Servo embedded as a library.

---

## Stage 0: Groundwork ✅ (part of Stage 1)

- Cargo workspace layout, `rust-toolchain.toml`, `.gitignore`.
- Pick the Servo integration strategy.
  - **Engine features:** the `servo` crate's default features leave out WebGL, WebGPU and `crypto.subtle`, so we enable `webgl`, `webgpu`, `subtlecrypto` and `brotli-compression-stream` explicitly. Several implemented-but-off web APIs are switched on in `src/engine_prefs.rs`, and the shims for engine gaps live in `src/compat.rs`.
- **Decision:** depend on the published `servo` crate (crates.io, 0.8.x) rather than vendoring the Servo tree and building with `mach`. We keep the PRD's goal of a custom embedder, and avoid maintaining a fork of the full Servo build. If we need to patch the engine later, we can switch to a `[patch]` git dependency.
- Write down the build prerequisites.

## Stage 1: Engine Integration (PRD Milestone 1) ✅ done (WebGL1/2 confirmed after enabling the engine features)

**Goal:** our own binary opens a native window, and Servo renders a real web page in it.

- Minimal embedder: winit window → `WindowRenderingContext` → `Servo` → `WebView`.
- Hook up the event loop (Servo waker → winit user events).
- Forward input: mouse move/click, scroll wheel, keyboard, resize, HiDPI scale.
- Delegate callbacks: page title → window title, load status, URL changes, crash notifications (log them, don't panic).
- Temporary keyboard navigation until we have a UI: ⌘[ back, ⌘] forward, ⌘R reload, ⌘Q quit.
- Start URL from the CLI argument.

**Exit criteria**
- `cargo run --release -- https://servo.org` renders the page.
- Scrolling, clicking links and typing in a text field all work.
- A WebGL demo page renders.
- Navigation errors (bad host) don't crash the app.

## Stage 2: Browser Shell UI (PRD Milestone 2, part 1) ✅ done

**Goal:** a usable single-window browser with browser chrome.

- egui toolbar rendered into the same GL surface, with the web content area below it.
- Address bar: URL vs. search detection, URL validation, default search engine.
- Back / forward / reload / stop buttons that track WebView state.
- Loading indicator, page title, favicon (optional).
- Focus routing between the egui chrome and the WebView.
- Keyboard shortcuts: ⌘L focus address bar, ⌘R, ⌘[ / ⌘], ⌘+ / ⌘- / ⌘0 zoom, Esc stop. (⌘T, ⌘W, ⌘⇧T and ⌃Tab move to Stage 3 because they need tabs.)
- Link-hover URL shown at the bottom-left.

## Stage 3: Tabs (PRD Milestone 2, part 2: FR-02) 🧪 built and running, waiting for your hands-on check

**Goal:** multiple tabs in one window.

- Tab Manager module: create, close, switch, reorder; track tab metadata.
- Only the active WebView is shown. The others are hidden (`hide()`/`show()`).
- Open new tabs from `window.open` / target=_blank (`request_create_new`).
- Recently-closed stack with restore.
- Shortcuts: ⌘T, ⌘W, ⌘⇧T, ⌃Tab / ⌃⇧Tab, ⌘⇧[ / ⌘⇧], ⌘1–⌘9. Middle-click a tab to close it; drag to reorder.
- (Restoring the previous session moves to Stage 4, because it needs storage.)

## UI pass (between Stages 7 and 4) 🧪 waiting for your check

- Tabs in the macOS title bar next to the traffic lights (drag empty space to move the window, double-click to zoom).
- SF Pro system font at regular and medium weights; one dark palette in `src/theme.rs`.
- Pill address bar with lock / not-secure / search icon, host emphasised, thin loading bar.
- Site initial tiles as placeholder favicons; faded tab-title overflow.
- DevTools restyled: underlined section tabs with error/warning badges, Chrome-style console rows with a text filter, stat cards, charts, per-tab memory bars, graphics cards.
- Dark new-tab page with the key shortcuts instead of a white about:blank.
- Not yet: light theme (comes with preferences in Stage 4), real favicons, menus.

## Stage 4: Persistence (PRD Milestone 2, part 3: FR-07, storage) 🧪 wired in, waiting for your check

**Goal:** state survives a restart.

> **Progress:** wired in. Profile at `~/Library/Application Support/Browser/browser.db`.
> - History recorded on page load (http/https/file only); titles updated as they arrive.
> - Session saved on every tab/URL change and on quit; restored on launch per the startup preference. A command-line URL overrides it.
> - Bookmarks: star in the address bar, Cmd+D.
> - Address-bar suggestions from bookmarks and history (arrow keys + Enter, or click).
> - Settings (Cmd+,): search engine, homepage, startup, memory saver (applies in Stage 6), clear history.
> - Not yet: a bookmarks/history browsing page, light theme, lazy restore (all restored tabs load at once until Stage 6 discarding).

- SQLite storage module (`rusqlite`, bundled), with schema migrations.
- History (visits, titles), bookmarks (basic), preferences.
- Session save/restore. Skip invalid or unreachable URLs gracefully.
- Preferences UI: homepage, search engine, theme, startup behaviour, memory-saving behaviour.

## Stage 5: Resource Sampling (PRD Milestone 3, part 1: FR-03) 🧪 wired in, waiting for your check

**Goal:** know what the browser costs.

> **Progress:** `crates/resources` is done and tested (process-tree RSS/CPU/threads, bounded sample history, tab activity states). Servo per-tab memory reports and wiring into the app are still to do.

- Process-level sampling (RSS, CPU %, thread count) via `libproc`/`sysinfo`.
- Servo memory reports (`profile_traits` mem reporter) for per-tab memory where it can be attributed.
- Track tab activity: last interaction time, visibility, whether the tab is animating or playing media.
- An in-memory ring buffer of samples, kept to a bounded size.

## Stage 6: Background Policies & Tab Discard (PRD Milestone 3, part 2) 🧪 built, waiting for your check

> **Progress:** done.
> - Memory saver: background tabs idle longer than the setting (default 30 min) are unloaded; tabs playing media, animating, still loading, or on a never-discard host are kept. They keep their place and title (dimmed) and reload when clicked.
> - Session restore is lazy: only the active tab loads at launch.
> - DevTools > Memory has an "Unload" button per background tab.
> - The page is only recomposited when it has a new frame (or on resize / tab switch), not on every chrome repaint.

**Goal:** inactive tabs stop costing resources.

- Throttle hidden tabs (hidden WebViews stop painting; rely on engine throttling where it exists).
- Configurable policies: discard after N minutes inactive, a memory-pressure threshold, an "never discard" list, and no discard for tabs that are playing media or have form input.
- Discard = save URL/title/scroll and drop the WebView. Restore = recreate the WebView when the tab is activated.
- Check that discarding a tab actually frees memory (measured using Stage 5).

## Stage 7: DevTools (PRD Milestone 4: FR-04, FR-06) 🧪 built, waiting for your check

**Goal:** native visibility into resource use.

- DevTools panel (Cmd+Opt+I, Cmd+Opt+J for the console), docked at the bottom or right, with Console / Performance / Memory / Graphics tabs: total memory, CPU, energy (watts on Apple Silicon; CPU wakeups/s and GPU time on Intel, which has no per-process energy counter), active and background tab counts.
- Per-tab table: memory, activity state, load status.
- Graphics: rendering backend, WebGL/WebGPU availability, frame timing.
- Console output panel (`show_console_message`).

## Stage 8: Network Inspector (PRD Milestone 4: FR-05) 🧪 built, waiting for your check

> **Progress:** DevTools > Network lists each request of the current tab (method, type, timing, waterfall), with URL filter, type chips, preserve-log, and a details pane (timing phases, request headers with credentials redacted). Requests come from Servo's `load_web_resource` hook; timings from the page's Resource Timing entries, polled once a second while the tab is open. Servo 0.8 doesn't expose status codes, response headers or (in practice) sizes, so those are marked as unavailable.

**Goal:** see what each page requests.

- Capture requests through `load_web_resource` / devtools hooks: URL, method, status, timing, size.
- Filter by resource type; group by tab.

## Stage 9: Benchmarking (PRD Milestone 5) 🧪 first results in

> **Progress:** `benchmarks/run.py` runs idle, 10/25/50-tab and graphics workloads against Brave and Firefox with warmed throwaway profiles and local pages; results in `benchmarks/results/`. First findings (2026-12-09, Intel i9): least memory at 10 tabs and less than Brave at every size; Firefox is lighter at 25+ tabs; idle CPU ~5% vs ~0–2% for the others (remaining wakeups spread over Servo's threads, not yet attributed). Tried stopping surfman's display link while idle; reverted because it halved animation frame rate.

**Goal:** reproducible comparisons with Brave and Firefox.

- Scripted workloads: idle, a 10/25/50-tab set, a graphics-heavy page, navigation timing.
- A harness that samples RSS/CPU/energy for each browser on the same hardware and writes the results to `benchmarks/`.
- Optimization passes based on the results.

## Stage 10: Alpha Packaging (PRD Milestone 6) (partly done)

> **Progress:** `scripts/bundle.sh [--universal]` builds Browser.app (Intel + Apple Silicon); `scripts/dmg.sh` builds a drag-to-install DMG and signs/notarizes it when a Developer ID is configured. Crash pass: fixed a Servo WebGL finalizer panic that aborted the whole app (`patches/servo-script`, regression page `tests/pages/webgl-vao-gc.html`). Next: per-tab content processes so one page can't take the browser down.

**Goal:** an installable macOS Intel build.

- `.app` bundle (icon, Info.plist, resources), code signing, DMG.
- Security review: certificate validation, permission prompts, sandboxing evaluation.
- A known-limitations document, a crash/stability pass, CI build.

---

## MVP checkpoint

The PRD's MVP (§8) is done after **Stages 1–7**, plus the packaging part of Stage 10.
