//! Browser Core: engine initialization, WebView lifecycle, event-loop integration.
//!
//! Rendering: every tab's WebView shares one offscreen rendering context; only
//! the active one is shown. Servo paints it into the offscreen framebuffer, egui
//! draws the browser chrome into the window, and an egui paint callback blits
//! the page framebuffer into the content area.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_glow::EguiGlow;
use euclid::Scale;
use log::{debug, error, info, warn};
use servo::{
    CreateNewWebViewRequest, Cursor, DevicePoint, EventLoopWaker, InputEvent, LoadStatus,
    MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, OffscreenRenderingContext,
    RenderingContext, Servo, ServoBuilder, WebView, WebViewBuilder, WebViewDelegate, WheelEvent,
    WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

use browser_resources::{ProcessSample, SamplerThread};
use browser_storage::{Preferences, Session, SessionTab, StartupBehavior, Storage};

use crate::chrome::{self, TAB_STRIP_HEIGHT, TOOLBAR_HEIGHT, TabAction, Toolbar, ToolbarAction};
use crate::devtools::{self, DevTools, DevToolsAction, Dock, GraphicsInfo, Section, TabRow};
use crate::monitor::{self, ConsoleEntry, Level, Monitor};
use crate::settings::{Settings, SettingsAction};
use crate::tabs::{TabManager, TabMeta};
use crate::{input, navigation};

const APP_NAME: &str = "Browser";
const ZOOM_STEP: f32 = 1.1;
const NEW_TAB_URL: &str = "about:blank";

#[derive(Debug)]
pub enum AppEvent {
    /// Servo wants its event loop spun.
    Servo,
    /// egui wants a repaint after the given delay.
    EguiRepaint(Duration),
    /// A process resource sample from the sampler thread.
    Sample(ProcessSample),
    /// Explicit memory-report entries: (first path segment, bytes).
    MemoryReport(Vec<(String, u64)>),
    /// New-tab background pixels, or None if none could be loaded.
    Wallpaper(Option<egui::ColorImage>),
}

/// New-tab background, loaded the first time a new tab is shown.
enum Wallpaper {
    NotLoaded,
    Loading,
    Ready(egui::TextureHandle),
    Unavailable,
}

/// Sample rarely while nobody is looking, every second while DevTools is open.
const SAMPLE_INTERVAL_IDLE: Duration = Duration::from_secs(5);
const SAMPLE_INTERVAL_DEVTOOLS: Duration = Duration::from_secs(1);
/// Per-tab memory reports walk the engine's heaps; refresh them at most this often.
const MEMORY_REPORT_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Waker(EventLoopProxy<AppEvent>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        // Fails only when the event loop has already exited.
        let _ = self.0.send_event(AppEvent::Servo);
    }
}

/// Save the page as a PNG once it has loaded and settled, then exit.
pub struct Capture {
    pub path: std::path::PathBuf,
    pub settle: Duration,
}

/// Give up waiting for the load to complete after this long and capture anyway.
const CAPTURE_LOAD_TIMEOUT: Duration = Duration::from_secs(30);

pub enum App {
    Initial {
        proxy: EventLoopProxy<AppEvent>,
        start_urls: Vec<Url>,
        capture: Option<Capture>,
        devtools: bool,
    },
    Running(Rc<BrowserWindow>),
    Exiting,
}

impl App {
    pub fn new(
        event_loop: &EventLoop<AppEvent>,
        start_urls: Vec<Url>,
        capture: Option<Capture>,
        devtools: bool,
    ) -> Self {
        Self::Initial {
            proxy: event_loop.create_proxy(),
            start_urls,
            capture,
            devtools,
        }
    }
}

pub struct BrowserWindow {
    /// Handle to ourselves, to register as the delegate of new WebViews.
    me: Weak<BrowserWindow>,
    window: Window,
    servo: Servo,
    window_context: Rc<WindowRenderingContext>,
    webview_context: Rc<OffscreenRenderingContext>,
    /// `None` handle: the tab is unloaded (discarded, or restored but not
    /// yet opened); it is loaded from `meta.url` when activated.
    tabs: RefCell<TabManager<Option<WebView>>>,
    /// Compatibility shims injected into every page.
    content_manager: Rc<servo::UserContentManager>,
    egui: RefCell<EguiGlow>,
    toolbar: RefCell<Toolbar>,
    /// Where the page is drawn, in egui points (window-relative).
    content_rect: Cell<egui::Rect>,
    cursor_position: Cell<PhysicalPosition<f64>>,
    cursor_in_content: Cell<bool>,
    page_cursor: Cell<Cursor>,
    modifiers: Cell<ModifiersState>,
    next_egui_repaint: Cell<Option<Instant>>,
    /// Set when the last tab closes; the event loop exits on its next turn.
    exit_requested: Cell<bool>,
    capture: Option<Capture>,
    /// When to take the capture; set once the page has loaded.
    capture_at: Cell<Option<Instant>>,
    proxy: EventLoopProxy<AppEvent>,
    next_tab_id: Cell<u64>,
    monitor: RefCell<Monitor>,
    devtools: RefCell<DevTools>,
    graphics: GraphicsInfo,
    sampler: RefCell<Option<SamplerThread>>,
    last_memory_report: Cell<Option<Instant>>,
    wallpaper: RefCell<Wallpaper>,
    /// The active page produced a frame since the last redraw.
    page_frame_pending: Cell<bool>,
    /// The page must be recomposited before the next draw.
    needs_paint: Cell<bool>,
    /// History, bookmarks, preferences and session (in memory in capture mode).
    storage: Option<Storage>,
    prefs: RefCell<Preferences>,
    settings: RefCell<Settings>,
    /// Set while startup tabs are being opened, so the session isn't
    /// rewritten tab by tab.
    restoring: Cell<bool>,
    /// egui popups drawn over the page; clicks there don't reach the page.
    overlays: RefCell<Vec<egui::Rect>>,
    /// Resource Timing polling for the Network tab.
    last_timing_poll: Cell<Option<Instant>>,
    timing_poll_pending: Cell<bool>,
}

impl BrowserWindow {
    // ---- Tabs ----------------------------------------------------------

    /// The active tab's WebView.
    fn webview(&self) -> Option<WebView> {
        self.tabs.borrow().active().and_then(|t| t.handle.clone())
    }

    fn tab_index(&self, webview: &WebView) -> Option<usize> {
        let id = webview.id();
        self.tabs.borrow().position(|w| w.as_ref().is_some_and(|w| w.id() == id))
    }

    fn new_tab_id(&self) -> u64 {
        let id = self.next_tab_id.get() + 1;
        self.next_tab_id.set(id);
        id
    }

    fn tab_id(&self, webview: &WebView) -> Option<u64> {
        let index = self.tab_index(webview)?;
        self.tabs.borrow().iter().nth(index).map(|t| t.meta.id)
    }

    fn active_tab_id(&self) -> Option<u64> {
        self.tabs.borrow().active().map(|t| t.meta.id)
    }

    /// The user interacted with the active tab.
    fn touch_active_tab(&self) {
        if let Some(id) = self.active_tab_id() {
            self.monitor.borrow_mut().activity_mut(id).touch(Instant::now());
        }
    }

    /// Cmd+Opt+I toggles DevTools; Cmd+Opt+J opens it on the console (or
    /// closes it if the console is already showing), as in Chrome.
    fn toggle_devtools(&self, section: Option<Section>) {
        let open = {
            let mut d = self.devtools.borrow_mut();
            match section {
                Some(section) if d.open && d.section != section => d.section = section,
                Some(section) => {
                    d.open = !d.open;
                    d.section = section;
                },
                None => d.open = !d.open,
            }
            d.open
        };
        self.set_devtools_open(open);
    }

    fn set_devtools_open(&self, open: bool) {
        self.devtools.borrow_mut().open = open;
        if let Some(sampler) = self.sampler.borrow().as_ref() {
            sampler.set_interval(if open { SAMPLE_INTERVAL_DEVTOOLS } else { SAMPLE_INTERVAL_IDLE });
        }
        self.window.request_redraw();
    }

    /// Ask Servo for a memory report; the result arrives as `AppEvent::MemoryReport`.
    fn request_memory_report(&self) {
        if self.monitor.borrow().memory_report_pending {
            return;
        }
        let proxy = self.proxy.clone();
        let callback = servo_base::generic_channel::GenericCallback::new(move |result| {
            let Ok(result): Result<servo::profile_traits::mem::MemoryReportResult, _> = result else {
                return;
            };
            use servo::profile_traits::mem::ReportKind;
            let entries = result
                .results
                .into_iter()
                .flat_map(|process| process.reports)
                .filter(|r| !matches!(r.kind, ReportKind::NonExplicitSize))
                .filter_map(|r| Some((r.path.first()?.clone(), r.size as u64)))
                .collect();
            let _ = proxy.send_event(AppEvent::MemoryReport(entries));
        });
        match callback {
            Ok(callback) => {
                self.monitor.borrow_mut().memory_report_pending = true;
                self.last_memory_report.set(Some(Instant::now()));
                self.servo.create_memory_report(callback);
            },
            Err(e) => warn!("could not request memory report: {e:?}"),
        }
    }

    fn on_memory_report(&self, entries: Vec<(String, u64)>) {
        let urls: Vec<String> = self.tabs.borrow().iter().filter_map(|t| t.meta.url.clone()).collect();
        let mut snapshot =
            monitor::attribute_memory(entries.iter().map(|(p, s)| (p.as_str(), *s)), &urls);
        snapshot.taken_at = Some(Instant::now());
        let mut monitor = self.monitor.borrow_mut();
        monitor.memory = Some(snapshot);
        monitor.memory_report_pending = false;
        drop(monitor);
        self.window.request_redraw();
    }

    fn apply_devtools_action(&self, action: DevToolsAction) {
        match action {
            DevToolsAction::ActivateTab(i) => self.activate_tab(i),
            DevToolsAction::CloseTab(i) => self.close_tab(i),
            DevToolsAction::MeasureMemory => self.request_memory_report(),
            DevToolsAction::DiscardTab(i) => self.discard_tab(i),
            DevToolsAction::Close => self.set_devtools_open(false),
        }
    }

    /// Ask the active page for Resource Timing entries it hasn't reported yet.
    fn poll_resource_timing(&self) {
        let (Some(webview), Some(tab)) = (self.webview(), self.active_tab_id()) else { return };
        let cursor = self.monitor.borrow().network.cursor(tab);
        self.last_timing_poll.set(Some(Instant::now()));
        self.timing_poll_pending.set(true);
        let me = self.me.clone();
        webview.evaluate_javascript(crate::network::timing_script(cursor), move |result| {
            let Some(state) = me.upgrade() else { return };
            state.timing_poll_pending.set(false);
            if let Ok(servo::JSValue::String(json)) = result {
                let entries = crate::network::parse_timings(&json);
                if !entries.is_empty() {
                    state.monitor.borrow_mut().network.apply_timings(tab, entries);
                    state.window.request_redraw();
                }
            }
        });
    }

    /// Load an unloaded tab's page (on activation).
    fn load_if_unloaded(&self, index: usize) {
        let url = {
            let tabs = self.tabs.borrow();
            match tabs.iter().nth(index) {
                Some(t) if t.handle.is_none() => t.meta.url.clone(),
                _ => return,
            }
        };
        let url = url.and_then(|u| Url::parse(&u).ok()).unwrap_or_else(|| Url::parse(NEW_TAB_URL).unwrap());
        info!("loading unloaded tab: {url}");
        let webview = self.build_webview(WebViewBuilder::new(&self.servo, self.webview_context.clone()).url(url));
        let id = {
            let mut tabs = self.tabs.borrow_mut();
            if let Some(handle) = tabs.handle_mut(index) {
                *handle = Some(webview);
            }
            let meta = tabs.meta_mut(index);
            meta.map(|m| {
                m.loading = true;
                m.id
            })
        };
        if let Some(id) = id {
            self.monitor.borrow_mut().activity_mut(id).set_discarded(false);
        }
    }

    /// Unload a background tab's page to free its memory. It keeps its place,
    /// title and URL, and reloads when clicked.
    fn discard_tab(&self, index: usize) {
        let (webview, id) = {
            let mut tabs = self.tabs.borrow_mut();
            if tabs.active_index() == Some(index) {
                return;
            }
            let webview = tabs.handle_mut(index).and_then(Option::take);
            let id = tabs.meta_mut(index).map(|m| {
                m.loading = false;
                m.status_text = None;
                m.id
            });
            (webview, id)
        };
        let Some(webview) = webview else { return };
        info!("discarding background tab: {}", webview.url().map(|u| u.to_string()).unwrap_or_default());
        // Dropping the last handle closes the WebView and frees its memory.
        drop(webview);
        if let Some(id) = id {
            let mut monitor = self.monitor.borrow_mut();
            monitor.activity_mut(id).set_discarded(true);
            monitor.frames.forget_tab(id);
        }
        self.window.request_redraw();
    }

    /// Memory saver: unload background tabs idle for longer than the
    /// preference allows, except ones playing media or animating, still
    /// loading, or on a never-discard host.
    fn discard_idle_tabs(&self) {
        let prefs = self.prefs.borrow().clone();
        if !prefs.memory_saver {
            return;
        }
        // BROWSER_DISCARD_AFTER_SECS overrides the minutes (for testing).
        let after = std::env::var("BROWSER_DISCARD_AFTER_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .map(Duration::from_secs)
            .unwrap_or(Duration::from_secs(prefs.discard_after_minutes as u64 * 60));
        let now = Instant::now();
        let candidates: Vec<usize> = {
            let tabs = self.tabs.borrow();
            let monitor = self.monitor.borrow();
            let active = tabs.active_index();
            for (i, t) in tabs.iter().enumerate().filter(|(i, t)| Some(*i) != active && t.handle.is_some()) {
                let state = monitor.activity.get(&t.meta.id).map(|a| a.state(now, after));
                debug!("memory saver: tab {i} loading={} state={state:?}", t.meta.loading);
            }
            tabs.iter()
                .enumerate()
                .filter(|(i, t)| Some(*i) != active && t.handle.is_some() && !t.meta.loading)
                .filter(|(_, t)| {
                    let host = t.meta.url.as_deref().and_then(|u| Url::parse(u).ok()).and_then(|u| u.host_str().map(str::to_owned));
                    !host.is_some_and(|h| prefs.never_discard.iter().any(|n| h == *n || h.ends_with(&format!(".{n}"))))
                })
                .filter(|(_, t)| {
                    monitor.activity.get(&t.meta.id).is_some_and(|a| {
                        a.state(now, after) == browser_resources::ActivityState::Inactive
                    })
                })
                .map(|(i, _)| i)
                .collect()
        };
        for index in candidates {
            self.discard_tab(index);
        }
    }

    /// Open the first tabs: the command-line URL if given, else whatever
    /// the startup preference says.
    fn open_startup_tabs(&self, urls: Vec<Url>) {
        self.restoring.set(true);
        let prefs = self.prefs.borrow().clone();
        let homepage = Url::parse(&prefs.homepage)
            .unwrap_or_else(|_| navigation::resolve_input(navigation::DEFAULT_START_URL));
        match (urls.is_empty(), prefs.startup) {
            (false, _) => {
                // All load now (like other browsers); the first is shown.
                for url in urls {
                    let meta = TabMeta { id: self.new_tab_id(), url: Some(url.to_string()), loading: true, ..Default::default() };
                    let webview = self.build_webview(WebViewBuilder::new(&self.servo, self.webview_context.clone()).url(url));
                    self.tabs.borrow_mut().push(Some(webview), meta);
                }
                self.activate_tab(0);
            },
            (true, StartupBehavior::RestoreSession) => {
                let session = self.storage.as_ref().map(|s| s.load_session()).unwrap_or_default();
                let urls: Vec<Url> = session.tabs.iter().filter_map(|t| Url::parse(&t.url).ok()).collect();
                info!("restoring {} tab(s)", urls.len());
                if urls.is_empty() {
                    self.open_tab(homepage, false);
                } else {
                    // Only the active tab loads now; the rest load when
                    // first clicked, so a big session starts quickly.
                    let count = urls.len();
                    for (url, saved) in urls.into_iter().zip(&session.tabs) {
                        let meta = TabMeta {
                            id: self.new_tab_id(),
                            url: Some(url.to_string()),
                            title: saved.title.clone(),
                            ..Default::default()
                        };
                        self.tabs.borrow_mut().push(None, meta);
                    }
                    self.activate_tab(session.active_index.min(count - 1));
                }
            },
            (true, StartupBehavior::Homepage) => self.open_tab(homepage, false),
            (true, StartupBehavior::Blank) => self.open_tab(Url::parse(NEW_TAB_URL).unwrap(), true),
        }
        self.restoring.set(false);
        self.save_session();
    }

    /// BROWSER_DEBUG_UI=settings | newtab | suggest:<text> sets up UI state that
    /// capture mode can't reach by typing (for screenshots only).
    fn apply_debug_ui(&self) {
        let Ok(value) = std::env::var("BROWSER_DEBUG_UI") else { return };
        if value == "newtab" {
            self.open_tab(Url::parse(NEW_TAB_URL).unwrap(), false);
        } else if value == "settings" {
            self.settings.borrow_mut().toggle(&self.prefs.borrow());
        } else if let Some(text) = value.strip_prefix("suggest:") {
            self.toolbar.borrow_mut().debug_type(text);
        }
    }

    /// Remember the open tabs so they can be restored next launch. An
    /// empty window keeps the previous session (closing the last tab quits).
    fn save_session(&self) {
        if self.restoring.get() {
            return;
        }
        let Some(storage) = &self.storage else { return };
        let session = {
            let tabs = self.tabs.borrow();
            let active = tabs.active_index().unwrap_or(0);
            let mut session = Session::default();
            for (i, tab) in tabs.iter().enumerate() {
                let Some(url) = tab.meta.url.clone().filter(|u| u != NEW_TAB_URL) else { continue };
                if i <= active {
                    session.active_index = session.tabs.len();
                }
                session.tabs.push(SessionTab { url, title: tab.meta.title.clone() });
            }
            session
        };
        if session.tabs.is_empty() {
            return;
        }
        if let Err(e) = storage.save_session(&session) {
            warn!("could not save session: {e}");
        }
    }

    fn is_bookmarked(&self, url: Option<&str>) -> bool {
        match (&self.storage, url.filter(|u| *u != NEW_TAB_URL)) {
            (Some(storage), Some(url)) => storage.is_bookmarked(url).unwrap_or(false),
            _ => false,
        }
    }

    /// Cmd+D / the star: bookmark the current page, or remove its bookmark.
    fn toggle_bookmark(&self) {
        let Some(storage) = &self.storage else { return };
        let Some(meta) = self.tabs.borrow().active().map(|t| t.meta.clone()) else { return };
        let Some(url) = meta.url.filter(|u| u != NEW_TAB_URL) else { return };
        let now_bookmarked = if storage.is_bookmarked(&url).unwrap_or(false) {
            storage.remove_bookmark(&url).map(|_| false)
        } else {
            let title = meta.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| url.clone());
            storage.add_bookmark(&url, &title).map(|_| true)
        };
        match now_bookmarked {
            Ok(b) => self.toolbar.borrow_mut().bookmarked = b,
            Err(e) => warn!("bookmark: {e}"),
        }
        self.window.request_redraw();
    }

    /// Address-bar suggestions: matching bookmarks first, then history.
    fn update_suggestions(&self, query: &str) {
        let mut out: Vec<chrome::Suggestion> = Vec::new();
        if let (Some(storage), false) = (&self.storage, query.is_empty()) {
            let q = query.to_lowercase();
            for b in storage.bookmarks().unwrap_or_default() {
                if out.len() == 3 {
                    break;
                }
                if b.url.to_lowercase().contains(&q) || b.title.to_lowercase().contains(&q) {
                    out.push(chrome::Suggestion { url: b.url, title: Some(b.title), bookmarked: true });
                }
            }
            for h in storage.search_history(query, 10).unwrap_or_default() {
                if out.len() == 6 {
                    break;
                }
                if out.iter().any(|s| s.url == h.url) {
                    continue;
                }
                let bookmarked = storage.is_bookmarked(&h.url).unwrap_or(false);
                out.push(chrome::Suggestion { url: h.url, title: h.title, bookmarked });
            }
        }
        self.toolbar.borrow_mut().suggestions = out;
        self.window.request_redraw();
    }

    fn apply_settings_action(&self, action: SettingsAction) {
        match action {
            SettingsAction::Save(prefs) => {
                if let Some(storage) = &self.storage {
                    if let Err(e) = storage.save_preferences(&prefs) {
                        warn!("could not save settings: {e}");
                    }
                }
                self.toolbar.borrow_mut().search_name =
                    crate::settings::search_engine_name(&prefs.search_url).to_owned();
                *self.prefs.borrow_mut() = prefs;
            },
            SettingsAction::ClearHistory => {
                if let Some(storage) = &self.storage {
                    if let Err(e) = storage.clear_history() {
                        warn!("could not clear history: {e}");
                    }
                }
            },
        }
        self.window.request_redraw();
    }

    fn is_active(&self, webview: &WebView) -> bool {
        let active = self.tabs.borrow().active_index();
        active.is_some() && self.tab_index(webview) == active
    }

    fn delegate(&self) -> Rc<BrowserWindow> {
        self.me.upgrade().expect("BrowserWindow outlives its WebViews")
    }

    fn build_webview(&self, builder: WebViewBuilder) -> WebView {
        builder
            .user_content_manager(self.content_manager.clone())
            .hidpi_scale_factor(Scale::new(self.scale()))
            .delegate(self.delegate())
            .build()
    }

    fn open_tab(&self, url: Url, focus_address_bar: bool) {
        info!("new tab: {url}");
        let webview = self.build_webview(
            WebViewBuilder::new(&self.servo, self.webview_context.clone()).url(url.clone()),
        );
        let meta = TabMeta {
            id: self.new_tab_id(),
            url: Some(url.to_string()),
            loading: true,
            ..Default::default()
        };
        let index = self.tabs.borrow_mut().insert_after_active(Some(webview), meta);
        self.activate_tab(index);
        if focus_address_bar {
            self.toolbar.borrow_mut().focus_location();
        }
    }

    fn activate_tab(&self, index: usize) {
        if !self.tabs.borrow_mut().activate(index) {
            return;
        }
        self.load_if_unloaded(index);
        let (shown, hidden): (Option<WebView>, Vec<WebView>) = {
            let tabs = self.tabs.borrow();
            let shown = tabs.active().and_then(|t| t.handle.clone());
            let hidden = tabs
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .filter_map(|(_, t)| t.handle.clone())
                .collect();
            (shown, hidden)
        };
        // The offscreen page buffer still holds the previous tab's pixels.
        self.needs_paint.set(true);
        for webview in hidden {
            webview.hide();
            webview.set_focused(false);
        }
        if let Some(webview) = shown {
            webview.show();
            webview.set_focused(true);
        }
        // Record visibility for activity tracking.
        let now = Instant::now();
        let ids: Vec<(u64, bool)> = {
            let tabs = self.tabs.borrow();
            tabs.iter().enumerate().map(|(i, t)| (t.meta.id, i == index)).collect()
        };
        {
            let mut monitor = self.monitor.borrow_mut();
            for (id, visible) in ids {
                monitor.activity_mut(id).set_visible(visible, now);
            }
        }
        self.sync_chrome_to_active_tab();
        self.save_session();
    }

    fn close_tab(&self, index: usize) {
        let id = self.tabs.borrow().iter().nth(index).map(|t| t.meta.id);
        if let Some(id) = id {
            self.monitor.borrow_mut().forget_tab(id);
        }
        let closed = self.tabs.borrow_mut().close(index);
        // Dropping the last handle closes the WebView and frees its resources.
        drop(closed);
        let next = self.tabs.borrow().active_index();
        match next {
            Some(i) => self.activate_tab(i),
            None => self.exit_requested.set(true),
        }
    }

    fn close_active_tab(&self) {
        let active = self.tabs.borrow().active_index();
        if let Some(i) = active {
            self.close_tab(i);
        }
    }

    fn reopen_closed_tab(&self) {
        let closed = self.tabs.borrow_mut().pop_recently_closed();
        let Some(closed) = closed else { return };
        let Ok(url) = Url::parse(&closed.url) else { return };
        let webview = self.build_webview(
            WebViewBuilder::new(&self.servo, self.webview_context.clone()).url(url),
        );
        let meta = TabMeta {
            id: self.new_tab_id(),
            url: Some(closed.url),
            title: closed.title,
            loading: true,
            ..Default::default()
        };
        let index = self.tabs.borrow_mut().insert(closed.index, Some(webview), meta);
        self.activate_tab(index);
    }

    fn cycle_tab(&self, delta: isize) {
        self.tabs.borrow_mut().cycle(delta);
        let active = self.tabs.borrow().active_index();
        if let Some(i) = active {
            self.activate_tab(i);
        }
    }

    /// Show the active tab's state in the toolbar and window title.
    fn sync_chrome_to_active_tab(&self) {
        let meta = self.tabs.borrow().active().map(|t| t.meta.clone()).unwrap_or_default();
        {
            let mut toolbar = self.toolbar.borrow_mut();
            toolbar.reset_location(meta.url.as_deref().filter(|u| *u != NEW_TAB_URL).unwrap_or(""));
            toolbar.bookmarked = self.is_bookmarked(meta.url.as_deref());
            Self::copy_nav_state(&meta, &mut toolbar);
        }
        let title = match meta.title.as_deref().filter(|t| !t.trim().is_empty()) {
            Some(t) => format!("{t} — {APP_NAME}"),
            None => APP_NAME.to_string(),
        };
        self.window.set_title(&title);
        self.window.request_redraw();
    }

    fn copy_nav_state(meta: &TabMeta, toolbar: &mut Toolbar) {
        toolbar.can_go_back = meta.can_go_back;
        toolbar.can_go_forward = meta.can_go_forward;
        toolbar.load_status = if meta.loading { LoadStatus::Started } else { LoadStatus::Complete };
    }

    /// Update one tab's metadata; refresh the chrome if it's the active tab.
    fn update_tab(&self, webview: &WebView, f: impl FnOnce(&mut TabMeta)) {
        let Some(index) = self.tab_index(webview) else { return };
        if let Some(meta) = self.tabs.borrow_mut().meta_mut(index) {
            f(meta);
        }
        self.window.request_redraw();
    }

    // ---- Geometry & input ----------------------------------------------

    fn scale(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    /// Content area size in physical pixels.
    fn content_size_px(&self) -> PhysicalSize<u32> {
        let r = self.content_rect.get();
        let s = self.scale();
        PhysicalSize::new(
            ((r.width() * s).round() as u32).max(1),
            ((r.height() * s).round() as u32).max(1),
        )
    }

    /// Convert a window position to page coordinates, if it's over the page.
    fn to_page_point(&self, position: PhysicalPosition<f64>) -> Option<DevicePoint> {
        let s = self.scale() as f64;
        let rect = self.content_rect.get();
        let logical = egui::pos2((position.x / s) as f32, (position.y / s) as f32);
        if self.overlays.borrow().iter().any(|r| r.contains(logical)) {
            return None;
        }
        rect.contains(logical).then(|| {
            DevicePoint::new(
                position.x as f32 - rect.min.x * s as f32,
                position.y as f32 - rect.min.y * s as f32,
            )
        })
    }

    fn send_input(&self, event: InputEvent) {
        if let Some(webview) = self.webview() {
            webview.notify_input_event(event);
        }
    }

    fn apply_page_cursor(&self) {
        match input::cursor_icon(self.page_cursor.get()) {
            Some(icon) => {
                self.window.set_cursor_visible(true);
                self.window.set_cursor(icon);
            },
            None => self.window.set_cursor_visible(false),
        }
    }

    fn handle_mouse_move(&self, position: PhysicalPosition<f64>) {
        self.cursor_position.set(position);
        match self.to_page_point(position) {
            Some(point) => {
                self.cursor_in_content.set(true);
                self.send_input(InputEvent::MouseMove(MouseMoveEvent::new(point.into())));
            },
            None => {
                if self.cursor_in_content.replace(false) {
                    self.send_input(InputEvent::MouseLeftViewport(
                        MouseLeftViewportEvent::default(),
                    ));
                }
            },
        }
    }

    // ---- Navigation ----------------------------------------------------

    fn navigate(&self, input: &str) {
        let url = navigation::resolve_input_with(input, &self.prefs.borrow().search_url);
        info!("navigating to {url}");
        self.toolbar.borrow_mut().set_location(url.as_str());
        if let Some(webview) = self.webview() {
            webview.load(url);
            webview.set_focused(true);
        }
    }

    fn stop(&self) {
        if let Some(webview) = self.webview() {
            // The embedding API has no stop() yet; window.stop() does the same.
            webview.evaluate_javascript("window.stop()", |_| {});
        }
    }

    fn apply_toolbar_action(&self, action: ToolbarAction) {
        debug!("toolbar action {action:?}");
        let Some(webview) = self.webview() else { return };
        match action {
            ToolbarAction::Back => {
                if webview.can_go_back() {
                    webview.go_back(1);
                }
            },
            ToolbarAction::Forward => {
                if webview.can_go_forward() {
                    webview.go_forward(1);
                }
            },
            ToolbarAction::Reload => webview.reload(),
            ToolbarAction::Stop => self.stop(),
            ToolbarAction::Navigate(input) => self.navigate(&input),
            ToolbarAction::ToggleBookmark => self.toggle_bookmark(),
        }
    }

    fn apply_tab_action(&self, action: TabAction) {
        debug!("tab action {action:?}");
        match action {
            TabAction::Activate(i) => self.activate_tab(i),
            TabAction::Close(i) => self.close_tab(i),
            TabAction::New => self.open_tab(Url::parse(NEW_TAB_URL).unwrap(), true),
            TabAction::DragWindow => {
                let _ = self.window.drag_window();
            },
            TabAction::ToggleMaximize => self.window.set_maximized(!self.window.is_maximized()),
            TabAction::Move { from, to } => {
                self.tabs.borrow_mut().move_tab(from, to);
                self.save_session();
                self.window.request_redraw();
            },
        }
    }

    /// Browser-level keyboard shortcuts. Returns true if the event was consumed.
    fn handle_shortcut(&self, event: &winit::event::KeyEvent) -> bool {
        let pressed = event.state == ElementState::Pressed;
        let mods = self.modifiers.get();

        // Esc stops a loading page, unless the address bar is being edited.
        if let Key::Named(NamedKey::Escape) = event.logical_key {
            let address_bar_focused = self.egui.borrow().egui_ctx.egui_wants_keyboard_input();
            if pressed && !address_bar_focused && self.toolbar.borrow().is_loading() {
                self.stop();
            }
            return false;
        }

        // ⌃Tab / ⌃⇧Tab: next / previous tab.
        if let Key::Named(NamedKey::Tab) = event.logical_key {
            if mods.control_key() {
                if pressed {
                    self.cycle_tab(if mods.shift_key() { -1 } else { 1 });
                }
                return true;
            }
            return false;
        }

        if !mods.super_key() {
            return false;
        }
        // Cmd+Opt+I: DevTools. Cmd+Opt+J: DevTools console. Matched on the
        // physical key, because Opt changes the character macOS reports.
        if mods.alt_key() {
            use winit::keyboard::{KeyCode, PhysicalKey};
            let section = match event.physical_key {
                PhysicalKey::Code(KeyCode::KeyI) => None,
                PhysicalKey::Code(KeyCode::KeyJ) => Some(Section::Console),
                _ => return false,
            };
            if pressed {
                self.toggle_devtools(section);
            }
            return true;
        }
        let Key::Character(c) = &event.logical_key else {
            return false;
        };
        let key = c.to_lowercase();
        let shift = mods.shift_key();
        // Swallow both press and release of a handled shortcut, so the page
        // never sees half of it.
        let handled = match (key.as_str(), shift) {
            ("t", false) => self.on_press(pressed, || {
                self.open_tab(Url::parse(NEW_TAB_URL).unwrap(), true)
            }),
            ("t", true) => self.on_press(pressed, || self.reopen_closed_tab()),
            ("w", _) => self.on_press(pressed, || self.close_active_tab()),
            ("q", _) => self.on_press(pressed, || self.exit_requested.set(true)),
            ("l", _) => self.on_press(pressed, || {
                self.toolbar.borrow_mut().focus_location();
                self.window.request_redraw();
            }),
            ("r", _) => self.on_press(pressed, || self.apply_toolbar_action(ToolbarAction::Reload)),
            ("d", false) => self.on_press(pressed, || self.toggle_bookmark()),
            (",", false) => self.on_press(pressed, || {
                self.settings.borrow_mut().toggle(&self.prefs.borrow());
                self.window.request_redraw();
            }),
            // ⌘⇧[ / ⌘⇧]: previous / next tab (macOS convention).
            ("{", _) | ("[", true) => self.on_press(pressed, || self.cycle_tab(-1)),
            ("}", _) | ("]", true) => self.on_press(pressed, || self.cycle_tab(1)),
            ("[", false) => self.on_press(pressed, || self.apply_toolbar_action(ToolbarAction::Back)),
            ("]", false) => {
                self.on_press(pressed, || self.apply_toolbar_action(ToolbarAction::Forward))
            },
            ("=" | "+" | "-" | "0", _) => self.on_press(pressed, || {
                if let Some(webview) = self.webview() {
                    let zoom = match key.as_str() {
                        "=" | "+" => webview.page_zoom() * ZOOM_STEP,
                        "-" => webview.page_zoom() / ZOOM_STEP,
                        _ => 1.0,
                    };
                    webview.set_page_zoom(zoom.clamp(0.3, 5.0));
                }
            }),
            // ⌘1–⌘8 select a tab, ⌘9 the last one.
            (d @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"), false) => {
                let n: usize = d.parse().unwrap();
                self.on_press(pressed, || {
                    let len = self.tabs.borrow().len();
                    let index = if n == 9 { len.saturating_sub(1) } else { n - 1 };
                    if index < len {
                        self.activate_tab(index);
                    }
                })
            },
            _ => false,
        };
        if handled {
            debug!("shortcut ⌘{}{key} {:?}", if shift { "⇧" } else { "" }, event.state);
        }
        handled
    }

    /// Run `f` on key press; report the shortcut as handled either way.
    fn on_press(&self, pressed: bool, f: impl FnOnce()) -> bool {
        if pressed {
            f();
        }
        true
    }

    // ---- Painting --------------------------------------------------------

    fn redraw(&self) {
        let started = Instant::now();
        if std::env::var_os("BROWSER_TRACE_REDRAW").is_some() {
            let causes = self.egui.borrow().egui_ctx.repaint_causes();
            info!("redraw: needs_paint={} causes={causes:?}", self.needs_paint.get());
        }
        if let Err(e) = self.window_context.make_current() {
            warn!("could not make GL context current: {e:?}");
            return;
        }

        // Size the page to the content area laid out in the previous frame.
        if let Some(webview) = self.webview() {
            let size = self.content_size_px();
            if self.webview_context.size() != size {
                webview.resize(size);
                self.needs_paint.set(true);
            }
            // Recomposite the page only when it has something new; chrome-only
            // repaints (loading bar, hovers, typing) reuse the last page frame.
            if self.needs_paint.replace(false) {
                webview.paint();
            }
        }

        let (tab_actions, toolbar_actions, devtools_actions) = self.run_egui();

        self.window_context.prepare_for_rendering();
        {
            let mut egui = self.egui.borrow_mut();
            let size = self.window.inner_size();
            let bg = egui.egui_ctx.global_style().visuals.panel_fill.to_normalized_gamma_f32();
            egui_glow::painter::clear(egui.painter.gl(), [size.width, size.height], bg);
            egui.paint(&self.window);
        }
        self.maybe_capture();
        self.window_context.present();
        if let Some(tab) = self.active_tab_id() {
            let frame = crate::monitor::Frame {
                at: Instant::now(),
                draw_ms: started.elapsed().as_secs_f32() * 1000.0,
                page: self.page_frame_pending.replace(false),
            };
            self.monitor.borrow_mut().frames.push(tab, frame);
        }

        // Read the page's request timings while the Network tab is showing.
        let network_visible = {
            let d = self.devtools.borrow();
            d.open && d.section == Section::Network
        };
        if network_visible
            && !self.timing_poll_pending.get()
            && self.last_timing_poll.get().is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.poll_resource_timing();
        }

        // Keep per-tab memory fresh while the Memory tab is showing it.
        let memory_visible = {
            let d = self.devtools.borrow();
            d.open && d.section == Section::Memory
        };
        if memory_visible
            && self.last_memory_report.get().is_none_or(|t| t.elapsed() >= MEMORY_REPORT_INTERVAL)
        {
            self.request_memory_report();
        }

        for action in devtools_actions {
            self.apply_devtools_action(action);
        }
        for action in tab_actions {
            self.apply_tab_action(action);
        }
        for action in toolbar_actions {
            self.apply_toolbar_action(action);
        }
    }

    /// In capture mode, save the window once it's due and request exit.
    fn maybe_capture(&self) {
        let (Some(capture), Some(at)) = (&self.capture, self.capture_at.get()) else { return };
        if Instant::now() < at || self.exit_requested.get() {
            return;
        }
        let size = self.window_context.size();
        let rect = servo::DeviceIntRect::from_size(servo::DeviceIntSize::new(
            size.width as i32,
            size.height as i32,
        ));
        match self.window_context.read_to_image(rect) {
            Some(image) => match image.save(&capture.path) {
                Ok(()) => info!("captured {}x{} to {}", size.width, size.height, capture.path.display()),
                Err(e) => error!("could not save capture: {e}"),
            },
            None => error!("could not read page pixels for capture"),
        }
        self.exit_requested.set(true);
    }

    fn run_egui(&self) -> (Vec<TabAction>, Vec<ToolbarAction>, Vec<DevToolsAction>) {
        let mut tab_actions = Vec::new();
        let mut toolbar_actions = Vec::new();
        let mut devtools_actions = Vec::new();
        let (devtools_open, dock) = {
            let d = self.devtools.borrow();
            (d.open, d.dock)
        };
        let tab_rows: Vec<TabRow> = if devtools_open {
            let tabs = self.tabs.borrow();
            let active = tabs.active_index();
            tabs.iter()
                .enumerate()
                .map(|(i, t)| TabRow {
                    id: t.meta.id,
                    label: t.meta.label().to_owned(),
                    url: t.meta.url.clone(),
                    active: Some(i) == active,
                    loading: t.meta.loading,
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut content_rect = self.content_rect.get();
        let render_to_parent: Option<
            Arc<dyn Fn(&glow::Context, euclid::default::Rect<i32>) + Send + Sync>,
        > = self.webview_context.render_to_parent_callback().map(Arc::from);

        // Snapshot tab state so no RefCell borrow is held while drawing.
        let (labels, active, active_meta) = {
            let tabs = self.tabs.borrow();
            let labels: Vec<(String, Option<String>, bool, bool)> = tabs
                .iter()
                .map(|t| (t.meta.label().to_owned(), t.meta.url.clone(), t.meta.loading, t.handle.is_none()))
                .collect();
            (labels, tabs.active_index().unwrap_or(0), tabs.active().map(|t| t.meta.clone()))
        };
        let active_meta = active_meta.unwrap_or_default();
        let tab_views: Vec<chrome::TabView> = labels
            .iter()
            .map(|(label, url, loading, unloaded)| chrome::TabView {
                label,
                url: url.as_deref().filter(|u| *u != NEW_TAB_URL),
                loading: *loading,
                unloaded: *unloaded,
            })
            .collect();
        let current_url = active_meta.url.clone().filter(|u| u != NEW_TAB_URL);
        let on_new_tab = current_url.is_none() && !active_meta.loading;
        if on_new_tab && matches!(*self.wallpaper.borrow(), Wallpaper::NotLoaded) {
            *self.wallpaper.borrow_mut() = Wallpaper::Loading;
            let proxy = self.proxy.clone();
            crate::wallpaper::load_in_background(crate::wallpaper::desktop_wallpaper_path(), move |image| {
                let _ = proxy.send_event(AppEvent::Wallpaper(image));
            });
        }
        let wallpaper = match &*self.wallpaper.borrow() {
            Wallpaper::Ready(texture) => Some(texture.clone()),
            _ => None,
        };
        let status_text = active_meta.status_text.clone();
        Self::copy_nav_state(&active_meta, &mut self.toolbar.borrow_mut());

        let mut settings_actions = Vec::new();
        let mut overlays = Vec::new();
        let mut egui = self.egui.borrow_mut();
        egui.run(&self.window, |ui| {
            egui::Panel::top("tabs")
                .exact_size(TAB_STRIP_HEIGHT)
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .show(ui, |ui| {
                    tab_actions = chrome::tab_strip(ui, &tab_views, active);
                });

            egui::Panel::top("toolbar")
                .exact_size(TOOLBAR_HEIGHT)
                .frame(egui::Frame::NONE)
                .show_separator_line(false)
                .show(ui, |ui| {
                    toolbar_actions = self.toolbar.borrow_mut().ui(ui, current_url.as_deref());
                });

            if devtools_open {
                let panel = match dock {
                    Dock::Bottom => egui::Panel::bottom("devtools-bottom")
                        .default_size(devtools::DEFAULT_HEIGHT)
                        .size_range(120.0..=900.0),
                    Dock::Right => egui::Panel::right("devtools-right")
                        .default_size(devtools::DEFAULT_WIDTH)
                        .size_range(300.0..=1200.0),
                };
                let frame = egui::Frame::NONE
                    .fill(crate::theme::SURFACE)
                    .inner_margin(egui::Margin { left: 12, right: 12, top: 6, bottom: 8 });
                panel.resizable(true).frame(frame).show(ui, |ui| {
                    devtools_actions = self.devtools.borrow_mut().ui(
                        ui,
                        &mut self.monitor.borrow_mut(),
                        &tab_rows,
                        &self.graphics,
                    );
                });
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    content_rect = ui.max_rect();
                    if on_new_tab {
                        chrome::new_tab_page(ui, content_rect, wallpaper.as_ref());
                    } else if let Some(render_to_parent) = render_to_parent.clone() {
                        let callback = egui_glow::CallbackFn::new(move |info, painter| {
                            let vp = info.viewport_in_pixels();
                            let target = euclid::default::Rect::new(
                                euclid::default::Point2D::new(vp.left_px, vp.from_bottom_px),
                                euclid::default::Size2D::new(vp.width_px, vp.height_px),
                            );
                            render_to_parent(painter.gl(), target);
                        });
                        ui.painter().add(egui::PaintCallback {
                            rect: content_rect,
                            callback: Arc::new(callback),
                        });
                    }
                });

            overlays.extend(self.settings.borrow_mut().ui(ui.ctx(), &mut settings_actions));

            // Link-hover URL, bottom-left of the page, like other browsers.
            if let Some(text) = status_text.as_ref().filter(|t| !t.is_empty()) {
                egui::Area::new(egui::Id::unique("status"))
                    .fixed_pos(content_rect.left_bottom() + egui::vec2(4.0, -26.0))
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new(text.as_str()).small());
                        });
                    });
            }
        });
        drop(egui);

        overlays.extend(self.toolbar.borrow().popup_rect);
        *self.overlays.borrow_mut() = overlays;
        for action in settings_actions {
            self.apply_settings_action(action);
        }
        let query = self.toolbar.borrow_mut().take_query();
        if let Some(query) = query {
            self.update_suggestions(&query);
        }

        if content_rect != self.content_rect.get() {
            self.content_rect.set(content_rect);
            // Resize the page next frame.
            self.window.request_redraw();
        }
        // egui may have changed the cursor; restore the page's if hovering it.
        if self.cursor_in_content.get() {
            self.apply_page_cursor();
        }
        (tab_actions, toolbar_actions, devtools_actions)
    }
}

impl WebViewDelegate for BrowserWindow {
    fn notify_new_frame_ready(&self, webview: WebView) {
        if self.is_active(&webview) {
            self.page_frame_pending.set(true);
            self.needs_paint.set(true);
            self.window.request_redraw();
        }
    }

    fn notify_page_title_changed(&self, webview: WebView, title: Option<String>) {
        if let (Some(storage), Some(url), Some(title)) = (&self.storage, webview.url(), title.as_deref()) {
            if let Err(e) = storage.update_title(url.as_str(), title) {
                debug!("history title: {e}");
            }
        }
        self.update_tab(&webview, |m| m.title = title);
        self.save_session();
        if self.is_active(&webview) {
            self.sync_title();
        }
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        debug!("url changed: {url}");
        self.update_tab(&webview, |m| m.url = Some(url.to_string()));
        if self.is_active(&webview) {
            let shown = if url.as_str() == NEW_TAB_URL { "" } else { url.as_str() };
            let bookmarked = self.is_bookmarked(Some(url.as_str()));
            let mut toolbar = self.toolbar.borrow_mut();
            toolbar.set_location(shown);
            toolbar.bookmarked = bookmarked;
        }
        self.save_session();
    }

    fn notify_history_changed(&self, webview: WebView, entries: Vec<Url>, current: usize) {
        self.update_tab(&webview, |m| {
            m.can_go_back = current > 0;
            m.can_go_forward = current + 1 < entries.len();
        });
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        debug!("load status: {status:?}");
        if let (Some(capture), LoadStatus::Complete) = (&self.capture, status) {
            if self.is_active(&webview) {
                self.capture_at.set(Some(Instant::now() + capture.settle));
            }
        }
        self.update_tab(&webview, |m| {
            m.loading = matches!(status, LoadStatus::Started | LoadStatus::HeadParsed)
        });
        if status == LoadStatus::Complete {
            if let (Some(storage), Some(url)) = (&self.storage, webview.url()) {
                // Only http(s)/file pages are recorded (the storage layer filters).
                if let Err(e) = storage.record_visit(url.as_str(), webview.page_title().as_deref()) {
                    debug!("history: {e}");
                }
            }
        }
    }

    fn notify_status_text_changed(&self, webview: WebView, status: Option<String>) {
        self.update_tab(&webview, |m| m.status_text = status);
    }

    fn notify_cursor_changed(&self, webview: WebView, cursor: Cursor) {
        if !self.is_active(&webview) {
            return;
        }
        self.page_cursor.set(cursor);
        if self.cursor_in_content.get() {
            self.apply_page_cursor();
        }
    }

    fn request_create_new(&self, _parent: WebView, request: CreateNewWebViewRequest) {
        // target=_blank links and window.open(): open as a new foreground tab.
        let webview = self.build_webview(request.builder(self.webview_context.clone()));
        let id = self.new_tab_id();
        let index = self.tabs.borrow_mut().insert_after_active(
            Some(webview),
            TabMeta {
                id,
                loading: true,
                ..Default::default()
            },
        );
        self.activate_tab(index);
    }

    fn show_console_message(&self, webview: WebView, level: servo::ConsoleLogLevel, message: String) {
        use servo::ConsoleLogLevel as L;
        let url = webview.url().map(|u| u.to_string()).unwrap_or_default();
        debug!(target: "browser::console", "[{level:?}] {message} ({url})");
        let level = match level {
            L::Error => Level::Error,
            L::Warn => Level::Warn,
            L::Info => Level::Info,
            L::Debug | L::Trace => Level::Debug,
            L::Log | L::Dir | L::Table => Level::Log,
        };
        let tab = self.tab_id(&webview).unwrap_or(0);
        self.monitor.borrow_mut().console.push(ConsoleEntry {
            at: Instant::now(),
            tab,
            level,
            message,
        });
        if self.devtools.borrow().open {
            self.window.request_redraw();
        }
    }

    fn load_web_resource(&self, webview: WebView, load: servo::WebResourceLoad) {
        // Observe only: dropping `load` lets the request continue untouched.
        let Some(tab) = self.tab_id(&webview) else { return };
        let r = load.request();
        let headers = r
            .headers
            .iter()
            .map(|(k, v)| {
                let value = String::from_utf8_lossy(v.as_bytes());
                (k.as_str().to_owned(), crate::network::redact(k.as_str(), &value))
            })
            .collect();
        self.monitor.borrow_mut().network.on_request(
            tab,
            r.method.as_str().to_owned(),
            r.url.as_str().to_owned(),
            crate::network::Kind::from_destination(&format!("{:?}", r.destination)),
            r.is_for_main_frame,
            r.is_redirect,
            headers,
        );
        let network_visible = {
            let d = self.devtools.borrow();
            d.open && d.section == Section::Network
        };
        if network_visible {
            self.window.request_redraw();
        }
    }

    fn notify_animating_changed(&self, webview: WebView, animating: bool) {
        if let Some(id) = self.tab_id(&webview) {
            self.monitor.borrow_mut().activity_mut(id).set_animating(animating);
        }
    }

    fn notify_media_session_event(&self, webview: WebView, event: servo::MediaSessionEvent) {
        if let (Some(id), servo::MediaSessionEvent::PlaybackStateChange(state)) =
            (self.tab_id(&webview), event)
        {
            let playing = matches!(state, servo::MediaSessionPlaybackState::Playing);
            self.monitor.borrow_mut().activity_mut(id).set_playing_media(playing);
        }
    }

    fn notify_crashed(&self, webview: WebView, reason: String, _backtrace: Option<String>) {
        // A content crash must not take the whole application down.
        error!("page crashed ({:?}): {reason}", webview.url().map(|u| u.to_string()));
        self.update_tab(&webview, |m| {
            m.title = Some("Page crashed".into());
            m.loading = false;
        });
    }

    fn notify_closed(&self, webview: WebView) {
        // window.close() from the page.
        if let Some(index) = self.tab_index(&webview) {
            self.close_tab(index);
        }
    }
}

impl BrowserWindow {
    fn sync_title(&self) {
        let title = self
            .tabs
            .borrow()
            .active()
            .and_then(|t| t.meta.title.clone())
            .filter(|t| !t.trim().is_empty());
        self.window.set_title(&match title {
            Some(t) => format!("{t} — {APP_NAME}"),
            None => APP_NAME.to_string(),
        });
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Self::Initial { proxy, start_urls, capture, devtools: open_devtools } = self else {
            return;
        };

        let window = event_loop
            .create_window(
                window_attributes(),
            )
            .expect("failed to create window");

        let display_handle = event_loop.display_handle().expect("no display handle");
        let window_handle = window.window_handle().expect("no window handle");
        let window_context = Rc::new(
            WindowRenderingContext::new(display_handle, window_handle, window.inner_size())
                .expect("failed to create rendering context (GPU/GL unavailable?)"),
        );
        if let Err(e) = window_context.make_current() {
            warn!("could not make GL context current: {e:?}");
        }

        // Initial content area: everything below the chrome. Corrected after
        // the first egui layout pass.
        let chrome_height = TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT;
        let scale = window.scale_factor() as f32;
        let logical = window.inner_size().to_logical::<f32>(scale as f64);
        let content_rect = egui::Rect::from_min_max(
            egui::pos2(0.0, chrome_height),
            egui::pos2(logical.width, logical.height.max(chrome_height + 1.0)),
        );
        let content_px = PhysicalSize::new(
            ((content_rect.width() * scale) as u32).max(1),
            ((content_rect.height() * scale) as u32).max(1),
        );
        let webview_context = Rc::new(window_context.offscreen_context(content_px));

        let egui = EguiGlow::new(event_loop, window_context.glow_gl_api(), None, None, false);
        // Theme also turns off the blinking caret, which would wake the CPU
        // twice a second forever.
        crate::theme::apply(&egui.egui_ctx);
        let repaint_proxy = proxy.clone();
        egui.egui_ctx.set_request_repaint_callback(move |info| {
            let _ = repaint_proxy.send_event(AppEvent::EguiRepaint(info.delay));
        });

        let servo = ServoBuilder::default()
            .preferences(crate::engine_prefs::engine_preferences())
            .event_loop_waker(Box::new(Waker(proxy.clone())))
            .build();
        servo.setup_logging();

        // Capture runs must not touch the user's real history or session
        // (BROWSER_CAPTURE_PROFILE=1 opts in, for screenshots of a test profile).
        let storage = if capture.is_some() && std::env::var_os("BROWSER_CAPTURE_PROFILE").is_none() {
            Storage::open_in_memory().ok()
        } else {
            Storage::default_path()
                .and_then(|path| {
                    Storage::open(&path)
                        .map_err(|e| warn!("could not open {}: {e}; nothing will be saved", path.display()))
                        .ok()
                })
                .or_else(|| Storage::open_in_memory().ok())
        };
        let prefs = storage.as_ref().map(|s| s.preferences()).unwrap_or_default();
        let mut toolbar = Toolbar::new("");
        toolbar.search_name = crate::settings::search_engine_name(&prefs.search_url).to_owned();
        let content_manager = crate::compat::content_manager(&servo);
        let graphics = graphics_info(&window_context);

        let sample_proxy = proxy.clone();
        let sampler = SamplerThread::spawn(
            if *open_devtools { SAMPLE_INTERVAL_DEVTOOLS } else { SAMPLE_INTERVAL_IDLE },
            move |sample| {
                let _ = sample_proxy.send_event(AppEvent::Sample(sample));
            },
        )
        .map_err(|e| warn!("resource sampler unavailable: {e}"))
        .ok();

        let state = Rc::new_cyclic(|me| BrowserWindow {
            me: me.clone(),
            window,
            servo,
            window_context,
            webview_context,
            tabs: RefCell::new(TabManager::default()),
            content_manager,
            egui: RefCell::new(egui),
            toolbar: RefCell::new(toolbar),
            content_rect: Cell::new(content_rect),
            cursor_position: Cell::new(PhysicalPosition::new(0.0, 0.0)),
            cursor_in_content: Cell::new(false),
            page_cursor: Cell::new(Cursor::Default),
            modifiers: Cell::new(ModifiersState::empty()),
            next_egui_repaint: Cell::new(None),
            exit_requested: Cell::new(false),
            capture_at: Cell::new(capture.as_ref().map(|_| Instant::now() + CAPTURE_LOAD_TIMEOUT)),
            capture: capture.take(),
            proxy: proxy.clone(),
            next_tab_id: Cell::new(0),
            monitor: RefCell::new(Monitor::default()),
            devtools: RefCell::new(DevTools::new(*open_devtools)),
            graphics,
            sampler: RefCell::new(sampler),
            last_memory_report: Cell::new(None),
            wallpaper: RefCell::new(Wallpaper::NotLoaded),
            page_frame_pending: Cell::new(false),
            needs_paint: Cell::new(true),
            storage,
            prefs: RefCell::new(prefs),
            settings: RefCell::new(Settings::default()),
            restoring: Cell::new(false),
            overlays: RefCell::new(Vec::new()),
            last_timing_poll: Cell::new(None),
            timing_poll_pending: Cell::new(false),
        });

        state.open_startup_tabs(std::mem::take(start_urls));
        state.apply_debug_ui();
        *self = Self::Running(state);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        let Self::Running(state) = self else { return };
        match event {
            AppEvent::Servo => state.servo.spin_event_loop(),
            AppEvent::EguiRepaint(delay) if delay.is_zero() => state.window.request_redraw(),
            AppEvent::EguiRepaint(delay) => {
                let at = Instant::now() + delay;
                let next = state.next_egui_repaint.get().map_or(at, |t| t.min(at));
                state.next_egui_repaint.set(Some(next));
            },
            AppEvent::Sample(sample) => {
                state.monitor.borrow_mut().push_sample(sample);
                state.discard_idle_tabs();
                if state.devtools.borrow().open {
                    state.window.request_redraw();
                }
            },
            AppEvent::MemoryReport(entries) => state.on_memory_report(entries),
            AppEvent::Wallpaper(image) => {
                let loaded = match image {
                    Some(image) => {
                        let ctx = state.egui.borrow().egui_ctx.clone();
                        Wallpaper::Ready(ctx.load_texture("wallpaper", image, egui::TextureOptions::LINEAR))
                    },
                    None => Wallpaper::Unavailable,
                };
                *state.wallpaper.borrow_mut() = loaded;
                state.window.request_redraw();
            },
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Self::Running(state) = self else { return };
        if state.exit_requested.get() {
            event_loop.exit();
            return;
        }
        let mut next_wake = state.next_egui_repaint.get();
        if let Some(at) = state.capture_at.get().filter(|_| state.capture.is_some()) {
            if at <= Instant::now() {
                state.window.request_redraw();
            }
            next_wake = Some(next_wake.map_or(at, |t| t.min(at)));
        }
        match next_wake {
            Some(at) if at <= Instant::now() => {
                if state.next_egui_repaint.get().is_some_and(|t| t <= Instant::now()) {
                    state.next_egui_repaint.set(None);
                }
                state.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            },
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Self::Running(state) = self else { return };
        state.servo.spin_event_loop();

        // Browser shortcuts take priority over both the chrome and the page.
        if let WindowEvent::KeyboardInput { event: key, .. } = &event {
            if state.handle_shortcut(key) {
                return;
            }
        }

        // Give every event to egui first so the chrome stays in sync.
        let egui_response = state.egui.borrow_mut().on_window_event(&state.window, &event);
        if egui_response.repaint {
            state.window.request_redraw();
        }

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),

            WindowEvent::RedrawRequested => state.redraw(),

            WindowEvent::Resized(size) => {
                state.window_context.resize(size);
                state.window.request_redraw();
            },

            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let tabs: Vec<WebView> =
                    state.tabs.borrow().iter().filter_map(|t| t.handle.clone()).collect();
                for webview in tabs {
                    webview.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                }
                state.window.request_redraw();
            },

            WindowEvent::Focused(focused) => {
                if let Some(webview) = state.webview() {
                    webview.set_focused(focused);
                }
            },

            WindowEvent::ModifiersChanged(modifiers) => state.modifiers.set(modifiers.state()),

            WindowEvent::KeyboardInput { event, .. } => {
                state.touch_active_tab();
                // Keys go to the page unless the address bar has focus.
                let chrome_has_focus = state.egui.borrow().egui_ctx.egui_wants_keyboard_input();
                if !chrome_has_focus {
                    state.send_input(InputEvent::Keyboard(input::keyboard_event(
                        &event,
                        state.modifiers.get(),
                    )));
                }
            },

            WindowEvent::CursorMoved { position, .. } => state.handle_mouse_move(position),

            WindowEvent::CursorLeft { .. } => {
                if state.cursor_in_content.replace(false) {
                    state.send_input(InputEvent::MouseLeftViewport(
                        MouseLeftViewportEvent::default(),
                    ));
                }
            },

            WindowEvent::MouseInput { state: button_state, button, .. } => {
                if let Some(point) = state.to_page_point(state.cursor_position.get()) {
                    if button_state == ElementState::Pressed {
                        state.touch_active_tab();
                        if let Some(webview) = state.webview() {
                            webview.set_focused(true);
                        }
                    }
                    state.send_input(InputEvent::MouseButton(MouseButtonEvent::new(
                        input::mouse_action(button_state),
                        input::mouse_button(button),
                        point.into(),
                    )));
                }
            },

            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(point) = state.to_page_point(state.cursor_position.get()) {
                    state.send_input(InputEvent::Wheel(WheelEvent::new(
                        input::wheel_delta(delta),
                        point.into(),
                    )));
                }
            },

            _ => {},
        }

        if state.exit_requested.get() {
            event_loop.exit();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Drop the WebViews before Servo so the engine shuts down cleanly.
        if let Self::Running(state) = std::mem::replace(self, Self::Exiting) {
            state.save_session();
            drop(state.tabs.borrow_mut().drain());
            // Stop the sampler thread before tearing down the engine.
            drop(state.sampler.borrow_mut().take());
            state.egui.borrow_mut().destroy();
            state.servo.spin_event_loop();
        }
    }
}

/// Describe the GPU and graphics features for DevTools.
fn graphics_info(window_context: &WindowRenderingContext) -> GraphicsInfo {
    use glow::HasContext;
    let gl = window_context.glow_gl_api();
    // SAFETY: plain string queries on the current, valid GL context.
    let get = |p| unsafe { gl.get_parameter_string(p) };
    let prefs = crate::engine_prefs::engine_preferences();
    GraphicsInfo {
        vendor: get(glow::VENDOR),
        renderer: get(glow::RENDERER),
        gl_version: get(glow::VERSION),
        glsl_version: get(glow::SHADING_LANGUAGE_VERSION),
        // WebGL is compiled in (servo "webgl" feature); WebGL 2 and WebGPU are prefs.
        webgl: true,
        webgl2: prefs.dom_webgl2_enabled,
        webgpu: prefs.dom_webgpu_enabled,
    }
}

fn window_attributes() -> winit::window::WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title(APP_NAME)
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
    // Tabs live in the title bar, next to the traffic lights.
    #[cfg(target_os = "macos")]
    let attributes = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attributes
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    };
    attributes
}
