//! Browser chrome: the tab strip (in the title bar) and the toolbar.

use egui::text::LayoutJob;
use egui::{Align2, Color32, CornerRadius, Key, Pos2, Rect, Sense, Stroke, TextEdit, TextFormat, Ui, pos2, vec2};
use servo::LoadStatus;

use crate::theme;

/// Toolbar height in logical points.
pub const TOOLBAR_HEIGHT: f32 = 44.0;
/// Tab strip height in logical points. It doubles as the title bar.
pub const TAB_STRIP_HEIGHT: f32 = 40.0;
/// Room for the macOS close/minimise/zoom buttons at the left of the strip.
const TRAFFIC_LIGHTS_WIDTH: f32 = if cfg!(target_os = "macos") { 78.0 } else { 8.0 };

#[derive(Debug, PartialEq)]
pub enum TabAction {
    Activate(usize),
    Close(usize),
    New,
    Move { from: usize, to: usize },
    /// The empty part of the strip was dragged: move the window.
    DragWindow,
    /// The empty part of the strip was double-clicked: zoom the window.
    ToggleMaximize,
}

/// What the strip needs to know about each tab.
pub struct TabView<'a> {
    pub label: &'a str,
    pub url: Option<&'a str>,
    pub loading: bool,
    /// The page is unloaded to save memory; it reloads when clicked.
    pub unloaded: bool,
}

/// The tab strip, drawn as the window's title bar.
pub fn tab_strip(ui: &mut Ui, tabs: &[TabView], active: usize) -> Vec<TabAction> {
    let mut actions = Vec::new();
    let strip = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(strip, 0.0, theme::FRAME);

    // Background first, so tabs and buttons drawn later take precedence.
    let background = ui.interact(strip, ui.scope_id().with("strip-bg"), Sense::click_and_drag());
    if background.double_clicked() {
        actions.push(TabAction::ToggleMaximize);
    } else if background.drag_started() {
        actions.push(TabAction::DragWindow);
    }

    let tab_height = 32.0;
    let new_tab_size = 28.0;
    let left = strip.left() + TRAFFIC_LIGHTS_WIDTH;
    let available = strip.right() - left - new_tab_size - 16.0;
    let n = tabs.len().max(1) as f32;
    let tab_width = (available / n).clamp(72.0, 240.0);
    let top = strip.bottom() - tab_height;

    let rects: Vec<Rect> = (0..tabs.len())
        .map(|i| Rect::from_min_size(pos2(left + i as f32 * tab_width, top), vec2(tab_width, tab_height)))
        .collect();
    let mut dragged = None;
    let mut dropped = None;
    let mut hovered = None;

    for (i, tab) in tabs.iter().enumerate() {
        let rect = rects[i];
        let id = ui.scope_id().with(("tab", i));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let close_rect = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(18.0, 18.0));
        let close = ui.interact(close_rect, id.with("close"), Sense::click());
        let is_active = i == active;
        let is_hovered = response.hovered() || close.hovered();
        if is_hovered {
            hovered = Some(i);
        }

        if is_active {
            // The active tab is the toolbar's colour and flows into it.
            painter.rect_filled(
                rect,
                CornerRadius { nw: 9, ne: 9, sw: 0, se: 0 },
                theme::SURFACE,
            );
            // Small outward curves where the tab meets the toolbar.
            for (x, dir) in [(rect.left(), -1.0f32), (rect.right(), 1.0)] {
                let r = 8.0;
                let corner = Rect::from_min_size(
                    pos2(if dir < 0.0 { x - r } else { x }, rect.bottom() - r),
                    vec2(r, r),
                );
                painter.rect_filled(corner, 0.0, theme::SURFACE);
                painter.circle_filled(pos2(x + dir * r, rect.bottom() - r), r, theme::FRAME);
            }
        } else if is_hovered {
            painter.rect_filled(rect.shrink2(vec2(3.0, 4.0)), 7.0, theme::SURFACE.gamma_multiply(0.7));
        }

        let (font, color) = if is_active {
            (theme::font_medium(12.5), theme::TEXT)
        } else if tab.unloaded {
            (theme::font(12.5), theme::TEXT_FAINT)
        } else {
            (theme::font(12.5), theme::TEXT_MUTED)
        };
        let galley = painter.layout_no_wrap(tab.label.to_owned(), font, color);

        // Icon + title are centred in the tab as a group (leaving the close
        // button's space mirrored on the left); a title too long for that
        // starts at the left edge and fades out instead.
        let icon_size = 16.0;
        let icon_gap = 7.0;
        let side = 30.0;
        let group_width = icon_size + icon_gap + galley.size().x;
        let centered_left = rect.center().x - group_width / 2.0;
        let group_left = if centered_left >= rect.left() + side { centered_left } else { rect.left() + 12.0 };

        // Favicon slot: spinner while loading, else a letter tile for the site.
        let icon_center = pos2(group_left + icon_size / 2.0, rect.center().y);
        if tab.loading {
            egui::Spinner::new()
                .size(13.0)
                .color(theme::ACCENT)
                .paint_at(ui, Rect::from_center_size(icon_center, vec2(13.0, 13.0)));
        } else {
            site_tile(&painter, icon_center, tab.url);
        }

        let show_close = is_active || is_hovered;
        let text_right = if show_close { close_rect.left() - 4.0 } else { rect.right() - 12.0 };
        let text_left = group_left + icon_size + icon_gap;
        let clip = Rect::from_min_max(pos2(text_left, rect.top()), pos2(text_right, rect.bottom()));
        let text_pos = pos2(text_left, rect.center().y - galley.size().y / 2.0);
        let overflow = galley.size().x > clip.width();
        painter.with_clip_rect(clip).galley(text_pos, galley, color);
        if overflow {
            // Fade the clipped end instead of cutting letters in half.
            let fill = if is_active {
                theme::SURFACE
            } else if is_hovered {
                theme::SURFACE.gamma_multiply(0.7)
            } else {
                theme::FRAME
            };
            fade_right(&painter, Rect::from_min_max(pos2(clip.right() - 18.0, rect.top() + 6.0), pos2(clip.right(), rect.bottom() - 6.0)), fill);
        }

        if show_close {
            if close.hovered() {
                painter.rect_filled(close_rect, 9.0, theme::RAISED);
            }
            let color = if close.hovered() { theme::TEXT } else { theme::TEXT_FAINT };
            paint_icon(&painter, Icon::Close, close_rect.center(), Stroke::new(1.4, color));
        }

        let response = if tab.unloaded {
            response.on_hover_text(format!("{}\nUnloaded to save memory; click to reload", tab.label))
        } else {
            response.on_hover_text(tab.label)
        };
        if close.clicked() || response.middle_clicked() {
            actions.push(TabAction::Close(i));
        } else if response.clicked() || response.drag_started() {
            actions.push(TabAction::Activate(i));
        }
        if response.dragged() {
            dragged = Some(i);
        }
        if response.drag_stopped() {
            if let Some(pointer) = ui.ctx().pointer_latest_pos() {
                dropped = Some((i, pointer.x));
            }
        }
    }

    // Dividers between inactive, unhovered neighbours.
    for i in 1..tabs.len() {
        let touches = |j: usize| j == active || Some(j) == hovered;
        if !touches(i) && !touches(i - 1) {
            let x = rects[i].left();
            painter.vline(x, (rects[i].top() + 9.0)..=(rects[i].bottom() - 9.0), Stroke::new(1.0, theme::BORDER));
        }
    }

    if let (Some(from), Some(pointer)) = (dragged, ui.ctx().pointer_latest_pos()) {
        let to = drop_index(&rects, pointer.x);
        if to != from {
            let x = if to > from { rects[to].right() } else { rects[to].left() };
            painter.vline(x, rects[to].y_range(), Stroke::new(2.0, theme::ACCENT));
        }
    }
    if let Some((from, x)) = dropped {
        let to = drop_index(&rects, x);
        if to != from {
            actions.push(TabAction::Move { from, to });
        }
    }

    let after = rects.last().map_or(left, |r| r.right()) + 6.0;
    let plus = Rect::from_center_size(pos2(after + new_tab_size / 2.0, top + tab_height / 2.0), vec2(new_tab_size, new_tab_size));
    if icon_button_at(ui, plus, Icon::Plus, "New tab (Cmd+T)", true) {
        actions.push(TabAction::New);
    }
    actions
}

/// Drawn instead of the blank page in a new tab: the desktop wallpaper
/// (when loaded) under a soft scrim, with the shortcuts people need first.
pub fn new_tab_page(ui: &Ui, rect: Rect, background: Option<&egui::TextureHandle>) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, theme::FRAME);
    if let Some(texture) = background {
        // Cover: fill the area, cropping the image's overflow evenly.
        let [w, h] = texture.resolution().map(|v| v as f32);
        let (img_aspect, area_aspect) = (w / h, rect.width() / rect.height());
        let uv = if img_aspect > area_aspect {
            let visible = area_aspect / img_aspect;
            Rect::from_min_max(pos2((1.0 - visible) / 2.0, 0.0), pos2((1.0 + visible) / 2.0, 1.0))
        } else {
            let visible = img_aspect / area_aspect;
            Rect::from_min_max(pos2(0.0, (1.0 - visible) / 2.0), pos2(1.0, (1.0 + visible) / 2.0))
        };
        p.image(texture.id(), rect, uv, Color32::WHITE);
        // Darken a little overall, more towards the top under the toolbar.
        p.rect_filled(rect, 0.0, Color32::from_black_alpha(70));
        let fade = Rect::from_min_size(rect.min, vec2(rect.width(), 120.0));
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(fade.left_top(), Color32::from_black_alpha(110));
        mesh.colored_vertex(fade.right_top(), Color32::from_black_alpha(110));
        mesh.colored_vertex(fade.right_bottom(), Color32::TRANSPARENT);
        mesh.colored_vertex(fade.left_bottom(), Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(mesh);
    }
    let on_image = background.is_some();
    let shadowed = |pos: Pos2, text: &str, font: egui::FontId, color: Color32| {
        if on_image {
            p.text(pos + vec2(0.0, 1.0), Align2::CENTER_CENTER, text, font.clone(), Color32::from_black_alpha(140));
        }
        p.text(pos, Align2::CENTER_CENTER, text, font, color);
    };
    let (title, body, faint) = if on_image {
        (Color32::WHITE, Color32::from_white_alpha(225), Color32::from_white_alpha(190))
    } else {
        (theme::TEXT, theme::TEXT_MUTED, theme::TEXT_FAINT)
    };

    let c = pos2(rect.center().x, rect.top() + rect.height() * 0.38);
    shadowed(c, "Browser", theme::font_medium(34.0), title);
    shadowed(
        c + vec2(0.0, 34.0),
        "Type in the address bar above to search Google or open a site.",
        theme::font(13.5),
        body,
    );
    let shortcuts = [
        ("Cmd+L", "Address bar"),
        ("Cmd+T", "New tab"),
        ("Cmd+Shift+T", "Reopen closed tab"),
        ("Cmd+Opt+I", "DevTools"),
    ];
    let col = 150.0;
    let left = c.x - col * shortcuts.len() as f32 / 2.0;
    for (i, (keys, what)) in shortcuts.iter().enumerate() {
        let x = left + col * (i as f32 + 0.5);
        let y = c.y + 92.0;
        let galley = p.layout_no_wrap((*keys).to_owned(), theme::font_medium(11.5), theme::TEXT);
        let chip = Rect::from_center_size(pos2(x, y), galley.size() + vec2(16.0, 8.0));
        let (fill, stroke) = if on_image {
            (Color32::from_black_alpha(120), Color32::from_white_alpha(40))
        } else {
            (theme::RAISED, theme::BORDER)
        };
        p.rect_filled(chip, 6.0, fill);
        p.rect_stroke(chip, 6.0, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
        p.galley(chip.center() - galley.size() / 2.0, galley, theme::TEXT);
        shadowed(pos2(x, y + 22.0), what, theme::font(11.5), faint);
    }
}

/// Placeholder favicon: the site's initial on a colour derived from its host.
fn site_tile(painter: &egui::Painter, center: Pos2, url: Option<&str>) {
    let host = url
        .and_then(|u| url::Url::parse(u).ok())
        .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_owned()));
    let rect = Rect::from_center_size(center, vec2(16.0, 16.0));
    let Some(host) = host else {
        // New tab / local page: a small hollow circle.
        painter.circle_stroke(center, 5.5, Stroke::new(1.3, theme::TEXT_FAINT));
        return;
    };
    const HUES: [Color32; 6] = [
        Color32::from_rgb(0x5b, 0x7f, 0xd6),
        Color32::from_rgb(0x3f, 0xa0, 0x87),
        Color32::from_rgb(0xc0, 0x6c, 0x4a),
        Color32::from_rgb(0x9a, 0x6a, 0xc9),
        Color32::from_rgb(0xc2, 0x9a, 0x3c),
        Color32::from_rgb(0xc2, 0x55, 0x7a),
    ];
    let hash = host.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    painter.rect_filled(rect, 4.0, HUES[hash as usize % HUES.len()]);
    let initial = host.chars().next().unwrap_or('?').to_uppercase().to_string();
    painter.text(center + vec2(0.0, 0.5), Align2::CENTER_CENTER, initial, theme::font_medium(10.0), Color32::WHITE);
}

/// Horizontal gradient from transparent to `fill`, to fade clipped text.
fn fade_right(painter: &egui::Painter, rect: Rect, fill: Color32) {
    let mut mesh = egui::Mesh::default();
    let clear = fill.gamma_multiply(0.0);
    mesh.colored_vertex(rect.left_top(), clear);
    mesh.colored_vertex(rect.right_top(), fill);
    mesh.colored_vertex(rect.right_bottom(), fill);
    mesh.colored_vertex(rect.left_bottom(), clear);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// Which slot a tab dropped at `x` should move to.
fn drop_index(rects: &[Rect], x: f32) -> usize {
    rects
        .iter()
        .position(|r| x < r.right())
        .unwrap_or(rects.len().saturating_sub(1))
}

#[derive(Debug, PartialEq)]
pub enum ToolbarAction {
    Back,
    Forward,
    Reload,
    Stop,
    /// Raw address-bar input; resolved to a URL by `navigation::resolve_input`.
    Navigate(String),
    /// Star in the address bar: bookmark or un-bookmark the current page.
    ToggleBookmark,
}

/// An address-bar suggestion from history or bookmarks.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub url: String,
    pub title: Option<String>,
    pub bookmarked: bool,
}

pub struct Toolbar {
    /// Address bar text.
    location: String,
    /// True while the user is editing the address bar; we don't overwrite it then.
    editing: bool,
    focus_requested: bool,
    blur_requested: bool,
    pub load_status: LoadStatus,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// Whether the current page is bookmarked (fills the star).
    pub bookmarked: bool,
    /// Shown in the empty address bar, e.g. "Google".
    pub search_name: String,
    /// Suggestions for the text being typed; filled in by the app.
    pub suggestions: Vec<Suggestion>,
    selected: Option<usize>,
    /// The text changed since suggestions were last computed.
    query_changed: bool,
    /// Where the suggestions dropdown was drawn last frame (it overlaps the page).
    pub popup_rect: Option<Rect>,
}

impl Toolbar {
    pub fn new(initial_location: &str) -> Self {
        Self {
            location: initial_location.to_owned(),
            editing: false,
            focus_requested: false,
            blur_requested: false,
            load_status: LoadStatus::Started,
            can_go_back: false,
            can_go_forward: false,
            bookmarked: false,
            search_name: "Google".into(),
            suggestions: Vec::new(),
            selected: None,
            query_changed: false,
            popup_rect: None,
        }
    }

    /// The text to look up suggestions for, once per change.
    pub fn take_query(&mut self) -> Option<String> {
        std::mem::take(&mut self.query_changed).then(|| self.location.trim().to_owned())
    }

    /// Pretend the user typed `text` into the focused address bar.
    pub fn debug_type(&mut self, text: &str) {
        self.location = text.to_owned();
        self.editing = true;
        self.focus_requested = true;
        self.query_changed = true;
    }

    fn close_suggestions(&mut self) {
        self.suggestions.clear();
        self.selected = None;
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.load_status, LoadStatus::Started | LoadStatus::HeadParsed)
    }

    /// The page navigated: show the new URL unless the user is typing.
    pub fn set_location(&mut self, url: &str) {
        if !self.editing {
            self.location = url.to_owned();
        }
    }

    /// Switch to showing a different tab's URL, abandoning any edit.
    pub fn reset_location(&mut self, url: &str) {
        self.location = url.to_owned();
        if self.editing {
            self.blur_requested = true;
        }
        self.editing = false;
    }

    /// Focus the address bar and select its contents (Cmd+L).
    pub fn focus_location(&mut self) {
        self.focus_requested = true;
    }

    pub fn ui(&mut self, ui: &mut Ui, current_url: Option<&str>) -> Vec<ToolbarAction> {
        let mut actions = Vec::new();
        let bar = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect_filled(bar, 0.0, theme::SURFACE);
        painter.hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));

        let size = 30.0;
        let mut x = bar.left() + 8.0;
        let cy = bar.center().y;
        let mut button = |ui: &mut Ui, icon, tip, enabled| {
            let rect = Rect::from_center_size(pos2(x + size / 2.0, cy), vec2(size, size));
            x += size + 2.0;
            icon_button_at(ui, rect, icon, tip, enabled)
        };
        if button(ui, Icon::Back, "Back (Cmd+[)", self.can_go_back) {
            actions.push(ToolbarAction::Back);
        }
        if button(ui, Icon::Forward, "Forward (Cmd+])", self.can_go_forward) {
            actions.push(ToolbarAction::Forward);
        }
        let loading = self.is_loading();
        if loading {
            if button(ui, Icon::Close, "Stop (Esc)", true) {
                actions.push(ToolbarAction::Stop);
            }
        } else if button(ui, Icon::Reload, "Reload (Cmd+R)", true) {
            actions.push(ToolbarAction::Reload);
        }

        // Address bar: a pill with a security/search icon and the URL.
        let pill = Rect::from_min_max(pos2(x + 6.0, cy - 15.0), pos2(bar.right() - 12.0, cy + 15.0));
        let edit_id = egui::Id::unique("address-bar");
        let focused = ui.memory(|m| m.has_focus(edit_id));
        let pill_hovered = ui.rect_contains_pointer(pill);
        let fill = if focused || !pill_hovered { theme::FIELD } else { Color32::from_rgb(0x1e, 0x20, 0x25) };
        painter.rect_filled(pill, 15.0, fill);
        if focused {
            painter.rect_stroke(pill, 15.0, Stroke::new(1.5, theme::ACCENT.gamma_multiply(0.8)), egui::StrokeKind::Inside);
        }

        let secure = current_url.is_some_and(|u| u.starts_with("https://"));
        let icon = if focused || current_url.is_none() {
            Icon::Search
        } else if secure {
            Icon::Lock
        } else {
            Icon::Info
        };
        let icon_color = if !focused && current_url.is_some() && !secure { theme::WARN } else { theme::TEXT_FAINT };
        paint_icon(&painter, icon, pos2(pill.left() + 17.0, cy), Stroke::new(1.4, icon_color));
        if !focused && current_url.is_some() {
            let tip = if secure { "Connection is secure (HTTPS)" } else { "Connection is not secure" };
            ui.interact(Rect::from_center_size(pos2(pill.left() + 17.0, cy), vec2(22.0, 22.0)), edit_id.with("sec"), Sense::hover())
                .on_hover_text(tip);
        }

        // A text-row-high box centred on the pill, so the text lines up
        // with the icon instead of sitting on egui's default top margin.
        let row_height = ui.fonts_mut(|f| f.row_height(&theme::font(13.5)));
        let show_star = current_url.is_some() && !focused;
        let text_rect = Rect::from_min_max(
            pos2(pill.left() + 32.0, cy - row_height / 2.0),
            pos2(pill.right() - if show_star { 40.0 } else { 14.0 }, cy + row_height / 2.0),
        );
        if show_star {
            let star = Rect::from_center_size(pos2(pill.right() - 19.0, cy), vec2(26.0, 26.0));
            let tip = if self.bookmarked { "Remove bookmark (Cmd+D)" } else { "Bookmark this page (Cmd+D)" };
            let response = ui.interact(star, edit_id.with("star"), Sense::click()).on_hover_text(tip);
            if response.hovered() {
                painter.rect_filled(star, 13.0, theme::RAISED);
            }
            let color = if self.bookmarked { theme::ACCENT } else if response.hovered() { theme::TEXT } else { theme::TEXT_FAINT };
            paint_star(&painter, star.center(), 6.5, self.bookmarked, color);
            if response.clicked() {
                actions.push(ToolbarAction::ToggleBookmark);
            }
        }

        // Arrow keys move through the suggestions (consumed before the text
        // field sees them).
        if focused && !self.suggestions.is_empty() {
            let n = self.suggestions.len();
            let (down, up) = ui.input_mut(|i| {
                (i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, Key::ArrowUp))
            });
            if down {
                self.selected = Some(self.selected.map_or(0, |s| (s + 1) % n));
            } else if up {
                self.selected = Some(self.selected.map_or(n - 1, |s| (s + n - 1) % n));
            }
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
            let job = url_layout(buf.as_str(), !focused);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let response = child.add(
            TextEdit::singleline(&mut self.location)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .hint_text(
                    egui::RichText::new(format!("Search {} or type a URL", self.search_name)).color(theme::TEXT_FAINT),
                )
                .desired_width(text_rect.width())
                .font(theme::font(13.5))
                .margin(vec2(0.0, 0.0))
                .layouter(&mut layouter),
        );

        if self.blur_requested {
            self.blur_requested = false;
            response.surrender_focus();
        }
        if self.focus_requested {
            self.focus_requested = false;
            response.request_focus();
            select_all(ui, &response, &self.location);
        }
        if response.gained_focus() {
            select_all(ui, &response, &self.location);
        }

        if response.changed() {
            self.query_changed = true;
            self.selected = None;
        }
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let escape = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
        self.editing = response.has_focus() && !self.blur_requested;

        // A click on the dropdown takes focus from the text field first, so
        // keep the dropdown while the pointer is over it.
        let over_popup = self.popup_rect.is_some_and(|r| ui.rect_contains_pointer(r));
        let mut picked = None;
        if (self.editing || over_popup) && !self.suggestions.is_empty() {
            picked = self.suggestions_popup(ui, pill);
        } else {
            self.popup_rect = None;
        }

        if let Some(url) = picked {
            self.location = url.clone();
            self.close_suggestions();
            self.popup_rect = None;
            actions.push(ToolbarAction::Navigate(url));
        } else if enter {
            let target = self
                .selected
                .and_then(|i| self.suggestions.get(i))
                .map_or_else(|| self.location.clone(), |s| s.url.clone());
            self.close_suggestions();
            actions.push(ToolbarAction::Navigate(target));
        } else if escape || (response.lost_focus() && !over_popup) {
            // Abandoned edit: go back to showing the real URL.
            self.close_suggestions();
            if let Some(url) = current_url {
                self.location = url.to_owned();
            }
        }

        // Thin indeterminate progress bar along the bottom edge while loading.
        if loading {
            let t = ui.input(|i| i.time) as f32;
            let w = bar.width();
            let seg = w * 0.25;
            let phase = (t * 0.9).fract();
            let start = bar.left() - seg + phase * (w + seg);
            let track = Rect::from_min_max(pos2(bar.left(), bar.bottom() - 2.0), bar.right_bottom());
            painter.with_clip_rect(track).rect_filled(
                Rect::from_min_max(pos2(start, track.top()), pos2(start + seg, track.bottom())),
                1.0,
                theme::ACCENT,
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
        actions
    }
}

impl Toolbar {
    /// The dropdown under the address bar. Returns a URL if one was clicked.
    fn suggestions_popup(&mut self, ui: &Ui, pill: Rect) -> Option<String> {
        let mut picked = None;
        let area = egui::Area::new(egui::Id::unique("address-suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(pill.left_bottom() + vec2(0.0, 6.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(theme::RAISED)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(12)
                    .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) })
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        let width = pill.width() - 12.0;
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, s) in self.suggestions.iter().enumerate() {
                            let (row, response) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
                            let p = ui.painter();
                            let selected = self.selected == Some(i);
                            if selected || response.hovered() {
                                p.rect_filled(row, 8.0, if selected { theme::ACCENT.gamma_multiply(0.25) } else { theme::SURFACE });
                            }
                            let icon_c = pos2(row.left() + 18.0, row.center().y);
                            if s.bookmarked {
                                paint_star(p, icon_c, 5.5, true, theme::ACCENT);
                            } else {
                                paint_clock(p, icon_c, theme::TEXT_FAINT);
                            }
                            let title = s.title.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(&s.url);
                            let text_left = row.left() + 38.0;
                            let title_g = p.layout_no_wrap(title.to_owned(), theme::font(13.0), theme::TEXT);
                            let max_title = (row.width() * 0.55).min(title_g.size().x);
                            let clip = Rect::from_min_max(pos2(text_left, row.top()), pos2(text_left + max_title, row.bottom()));
                            p.with_clip_rect(clip).galley(pos2(text_left, row.center().y - title_g.size().y / 2.0), title_g, theme::TEXT);
                            let url_left = text_left + max_title + 10.0;
                            if url_left < row.right() - 40.0 {
                                let shown = s.url.trim_start_matches("https://").trim_start_matches("http://");
                                let url_clip = Rect::from_min_max(pos2(url_left, row.top()), pos2(row.right() - 10.0, row.bottom()));
                                p.with_clip_rect(url_clip).text(
                                    pos2(url_left, row.center().y),
                                    Align2::LEFT_CENTER,
                                    format!("— {shown}"),
                                    theme::font(12.0),
                                    theme::TEXT_FAINT,
                                );
                            }
                            if response.clicked() {
                                picked = Some(s.url.clone());
                            }
                        }
                    });
            });
        self.popup_rect = Some(area.response.rect);
        picked
    }
}

/// Five-pointed star, filled or outlined.
fn paint_star(p: &egui::Painter, c: Pos2, r: f32, filled: bool, color: Color32) {
    let pts: Vec<Pos2> = (0..10)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let rr = if i % 2 == 0 { r } else { r * 0.45 };
            c + vec2(a.cos(), a.sin()) * rr
        })
        .collect();
    if filled {
        // Fan from the centre: the star isn't convex, but it is star-shaped.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(c, color);
        for pt in &pts {
            mesh.colored_vertex(*pt, color);
        }
        for i in 0..10u32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
        }
        p.add(mesh);
    } else {
        p.add(egui::Shape::closed_line(pts, Stroke::new(1.3, color)));
    }
}

fn paint_clock(p: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(1.3, color);
    p.circle_stroke(c, 5.5, s);
    p.line_segment([c, c + vec2(0.0, -3.2)], s);
    p.line_segment([c, c + vec2(2.4, 1.2)], s);
}

/// URL text with the host emphasised and the rest muted, as other browsers
/// do; while editing, all of it is plain text.
fn url_layout(text: &str, styled: bool) -> LayoutJob {
    let font = theme::font(13.5);
    let mut job = LayoutJob::default();
    let fmt = |color| TextFormat { font_id: font.clone(), color, valign: egui::Align::Center, ..Default::default() };
    let split = styled
        .then(|| {
            let after_scheme = text.find("://")? + 3;
            let host_end = text[after_scheme..].find('/').map_or(text.len(), |i| after_scheme + i);
            Some((after_scheme, host_end))
        })
        .flatten();
    match split {
        Some((a, b)) => {
            job.append(&text[..a], 0.0, fmt(theme::TEXT_FAINT));
            job.append(&text[a..b], 0.0, fmt(theme::TEXT));
            job.append(&text[b..], 0.0, fmt(theme::TEXT_FAINT));
        },
        None => job.append(text, 0.0, fmt(theme::TEXT)),
    }
    job
}

#[derive(Clone, Copy)]
enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Lock,
    Info,
    Search,
}

/// Round icon button at a fixed rect. Icons are vector-drawn, so they
/// don't depend on which symbol glyphs the fonts have.
fn icon_button_at(ui: &mut Ui, rect: Rect, icon: Icon, tooltip: &str, enabled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, ui.scope_id().with(("icon", rect.min.x as i32, rect.min.y as i32)), sense);
    let painter = ui.painter();
    if enabled && response.hovered() {
        let fill = if response.is_pointer_button_down_on() { theme::RAISED.gamma_multiply(1.4) } else { theme::RAISED };
        painter.rect_filled(rect, rect.height() / 2.0, fill);
    }
    let color = if enabled { theme::TEXT } else { theme::TEXT_FAINT.gamma_multiply(0.6) };
    paint_icon(painter, icon, rect.center(), Stroke::new(1.6, color));
    response.on_hover_text(tooltip).clicked() && enabled
}

fn paint_icon(painter: &egui::Painter, icon: Icon, c: Pos2, stroke: Stroke) {
    let r = 6.0;
    let rounded = |pts: Vec<Pos2>| egui::Shape::line(pts, stroke);
    match icon {
        Icon::Back | Icon::Forward => {
            let dir = if matches!(icon, Icon::Back) { -1.0 } else { 1.0 };
            let tip = pos2(c.x + dir * r, c.y);
            painter.line_segment([pos2(c.x - dir * r, c.y), tip], stroke);
            painter.add(rounded(vec![
                pos2(tip.x - dir * r * 0.75, c.y - r * 0.75),
                tip,
                pos2(tip.x - dir * r * 0.75, c.y + r * 0.75),
            ]));
        },
        Icon::Reload => {
            let n = 28;
            let start = -50f32.to_radians();
            let sweep = 300f32.to_radians();
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = start + sweep * i as f32 / n as f32;
                    pos2(c.x + r * a.cos(), c.y + r * a.sin())
                })
                .collect();
            let end = *pts.last().unwrap();
            painter.add(rounded(pts));
            // Arrowhead pointing along the arc's direction of travel.
            let a = start + sweep;
            let tangent = vec2(-a.sin(), a.cos());
            let normal = vec2(a.cos(), a.sin());
            let head = 3.2;
            painter.add(egui::Shape::convex_polygon(
                vec![end + tangent * head, end + normal * head, end - normal * head],
                stroke.color,
                Stroke::NONE,
            ));
        },
        Icon::Plus => {
            painter.line_segment([pos2(c.x - r, c.y), pos2(c.x + r, c.y)], stroke);
            painter.line_segment([pos2(c.x, c.y - r), pos2(c.x, c.y + r)], stroke);
        },
        Icon::Close => {
            let d = r * 0.65;
            painter.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x - d, c.y + d), pos2(c.x + d, c.y - d)], stroke);
        },
        Icon::Lock => {
            let body = Rect::from_center_size(pos2(c.x, c.y + 2.0), vec2(9.0, 7.0));
            painter.rect_filled(body, 1.5, stroke.color);
            let n = 12;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / n as f32);
                    pos2(c.x + 3.0 * a.cos(), body.top() - 1.0 + 3.0 * a.sin())
                })
                .collect();
            let mut shackle = vec![pos2(c.x - 3.0, body.top())];
            shackle.extend(pts);
            shackle.push(pos2(c.x + 3.0, body.top()));
            painter.add(rounded(shackle));
        },
        Icon::Info => {
            painter.circle_stroke(c, r, stroke);
            painter.line_segment([pos2(c.x, c.y - 0.5), pos2(c.x, c.y + 3.0)], stroke);
            painter.circle_filled(pos2(c.x, c.y - 3.0), 0.9, stroke.color);
        },
        Icon::Search => {
            let lens = pos2(c.x - 1.2, c.y - 1.2);
            painter.circle_stroke(lens, 4.2, stroke);
            painter.line_segment([lens + vec2(3.0, 3.0), lens + vec2(6.5, 6.5)], stroke);
        },
    }
}

fn select_all(ui: &Ui, response: &egui::Response, text: &str) {
    if let Some(mut state) = TextEdit::load_state(ui.ctx(), response.id) {
        let range = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        );
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), response.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_is_not_clobbered_while_editing() {
        let mut t = Toolbar::new("https://a.com/");
        t.editing = true;
        t.set_location("https://b.com/");
        assert_eq!(t.location, "https://a.com/");
        t.editing = false;
        t.set_location("https://b.com/");
        assert_eq!(t.location, "https://b.com/");
    }

    #[test]
    fn loading_states() {
        let mut t = Toolbar::new("");
        for (status, loading) in [
            (LoadStatus::Started, true),
            (LoadStatus::HeadParsed, true),
            (LoadStatus::Complete, false),
            (LoadStatus::Stopped, false),
        ] {
            t.load_status = status;
            assert_eq!(t.is_loading(), loading);
        }
    }
}

#[cfg(test)]
mod tab_strip_tests {
    use super::*;

    #[test]
    fn drop_index_by_position() {
        let rects: Vec<_> = (0..3)
            .map(|i| egui::Rect::from_min_size(pos2(i as f32 * 100.0, 0.0), vec2(100.0, 30.0)))
            .collect();
        assert_eq!(drop_index(&rects, 10.0), 0);
        assert_eq!(drop_index(&rects, 150.0), 1);
        assert_eq!(drop_index(&rects, 299.0), 2);
        assert_eq!(drop_index(&rects, 1000.0), 2);
    }
}
