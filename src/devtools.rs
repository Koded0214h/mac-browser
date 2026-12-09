//! Developer tools (PRD FR-04, FR-06): the panel you get with Cmd+Opt+I in
//! other browsers. Console, Performance (browser resource use), Memory
//! (per-tab), Graphics, Network.

use std::time::Instant;

use browser_resources::ActivityState;
use egui::{Align, Color32, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::monitor::{Level, Monitor};
use crate::network::{Kind, Request};
use crate::theme::{self, ACCENT, BAD, BORDER, GOOD, ORANGE, RAISED, TEXT, TEXT_FAINT, TEXT_MUTED, WARN};

pub const DEFAULT_HEIGHT: f32 = 300.0;
pub const DEFAULT_WIDTH: f32 = 460.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    #[default]
    Console,
    Performance,
    Memory,
    Graphics,
    Network,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dock {
    #[default]
    Bottom,
    Right,
}

/// UI state that persists between frames.
pub struct DevTools {
    pub open: bool,
    pub section: Section,
    pub dock: Dock,
    console_min_level: Level,
    /// Like other browsers' DevTools, the console shows the inspected
    /// (active) tab by default.
    console_active_tab_only: bool,
    console_filter: String,
    net_filter: String,
    net_kind: Option<Kind>,
    net_selected: Option<u64>,
}

impl Default for DevTools {
    fn default() -> Self {
        Self {
            open: false,
            section: Section::default(),
            dock: Dock::default(),
            console_min_level: Level::Log,
            console_active_tab_only: true,
            console_filter: String::new(),
            net_filter: String::new(),
            net_kind: None,
            net_selected: None,
        }
    }
}

pub struct TabRow {
    pub id: u64,
    pub label: String,
    pub url: Option<String>,
    pub active: bool,
    pub loading: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GraphicsInfo {
    pub vendor: String,
    pub renderer: String,
    pub gl_version: String,
    pub glsl_version: String,
    pub webgl: bool,
    pub webgl2: bool,
    pub webgpu: bool,
}

#[derive(Debug, PartialEq)]
pub enum DevToolsAction {
    ActivateTab(usize),
    CloseTab(usize),
    MeasureMemory,
    /// Unload a background tab's page to free its memory.
    DiscardTab(usize),
    Close,
}

impl DevTools {
    pub fn new(open: bool) -> Self {
        // BROWSER_DEVTOOLS_SECTION picks the starting section (for screenshots).
        let section = match std::env::var("BROWSER_DEVTOOLS_SECTION").as_deref() {
            Ok("performance") => Section::Performance,
            Ok("memory") => Section::Memory,
            Ok("graphics") => Section::Graphics,
            Ok("network") => Section::Network,
            _ => Section::Console,
        };
        Self {
            open,
            section,
            ..Default::default()
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        monitor: &mut Monitor,
        tabs: &[TabRow],
        graphics: &GraphicsInfo,
    ) -> Vec<DevToolsAction> {
        let mut actions = Vec::new();
        let now = Instant::now();
        self.header(ui, monitor, tabs, &mut actions);
        ui.add_space(8.0);

        match self.section {
            // The console manages its own scrolling (it sticks to the bottom).
            Section::Console => self.console(ui, monitor, tabs, now),
            Section::Network => self.network(ui, monitor, tabs),
            section => {
                egui::ScrollArea::vertical()
                    .id_salt(section)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match section {
                        Section::Performance => performance(ui, monitor, tabs, now),
                        Section::Memory => memory(ui, monitor, tabs, now, &mut actions),
                        Section::Graphics => graphics_section(ui, graphics),
                        Section::Console | Section::Network => unreachable!(),
                    });
            },
        }
        actions
    }

    /// Section tabs with an accent underline; dock and close on the right.
    fn header(&mut self, ui: &mut Ui, monitor: &Monitor, tabs: &[TabRow], actions: &mut Vec<DevToolsAction>) {
        let active_tab = tabs.iter().find(|t| t.active).map(|t| t.id);
        let (errors, warnings) = monitor
            .console
            .iter()
            .filter(|e| !self.console_active_tab_only || Some(e.tab) == active_tab)
            .fold((0, 0), |(e, w), m| match m.level {
                Level::Error => (e + 1, w),
                Level::Warn => (e, w + 1),
                _ => (e, w),
            });

        let row = ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (section, name) in [
                (Section::Console, "Console"),
                (Section::Performance, "Performance"),
                (Section::Memory, "Memory"),
                (Section::Graphics, "Graphics"),
                (Section::Network, "Network"),
            ] {
                let badges = if section == Section::Console { (errors, warnings) } else { (0, 0) };
                if header_tab(ui, name, self.section == section, true, badges) {
                    self.section = section;
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if small_icon_button(ui, "Close DevTools (Cmd+Opt+I)", |p, c, col| {
                    let d = 3.8;
                    let s = Stroke::new(1.4, col);
                    p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
                    p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
                }) {
                    actions.push(DevToolsAction::Close);
                }
                let (tip, other) = match self.dock {
                    Dock::Bottom => ("Dock to right", Dock::Right),
                    Dock::Right => ("Dock to bottom", Dock::Bottom),
                };
                if small_icon_button(ui, tip, move |p, c, col| {
                    // A window outline with the target dock side filled.
                    let r = Rect::from_center_size(c, vec2(12.0, 10.0));
                    p.rect_stroke(r, 2.0, Stroke::new(1.2, col), egui::StrokeKind::Inside);
                    let filled = match other {
                        Dock::Right => Rect::from_min_max(pos2(r.right() - 4.5, r.top()), r.right_bottom()),
                        Dock::Bottom => Rect::from_min_max(pos2(r.left(), r.bottom() - 4.0), r.right_bottom()),
                    };
                    p.rect_filled(filled, 1.0, col);
                }) {
                    self.dock = other;
                }
            });
        });
        // Hairline under the header, edge to edge of the panel.
        let y = row.response.rect.bottom() + 1.0;
        let panel = ui.clip_rect();
        ui.painter().hline(panel.x_range(), y, Stroke::new(1.0, BORDER));
    }

    fn console(&mut self, ui: &mut Ui, monitor: &mut Monitor, tabs: &[TabRow], now: Instant) {
        let active_tab = tabs.iter().find(|t| t.active).map(|t| t.id);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.console_filter)
                    .hint_text("Filter")
                    .desired_width(180.0)
                    .margin(vec2(8.0, 3.0)),
            );
            egui::ComboBox::from_id_salt("console-level")
                .selected_text(level_filter_name(self.console_min_level))
                .width(130.0)
                .show_ui(ui, |ui| {
                    for level in [Level::Debug, Level::Log, Level::Warn, Level::Error] {
                        ui.selectable_value(&mut self.console_min_level, level, level_filter_name(level));
                    }
                });
            ui.checkbox(&mut self.console_active_tab_only, "Current tab only");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Clear").on_hover_text("Clear console").clicked() {
                    monitor.console.clear();
                }
            });
        });
        ui.add_space(4.0);

        let labels: std::collections::HashMap<u64, &str> =
            tabs.iter().map(|t| (t.id, t.label.as_str())).collect();
        let filter = self.console_filter.to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("console-scroll")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut shown = 0;
                for entry in monitor.console.iter() {
                    if entry.level < self.console_min_level
                        || (self.console_active_tab_only && Some(entry.tab) != active_tab)
                        || (!filter.is_empty() && !entry.message.to_lowercase().contains(&filter))
                    {
                        continue;
                    }
                    shown += 1;
                    let source = (!self.console_active_tab_only)
                        .then(|| labels.get(&entry.tab).copied().unwrap_or("closed tab"));
                    console_row(ui, entry.level, &entry.message, &ago(now.saturating_duration_since(entry.at)), source);
                }
                if shown == 0 {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        let text = if monitor.console.iter().next().is_some() {
                            "No messages match the current filters."
                        } else {
                            "Nothing logged yet. console.log output, warnings and errors appear here."
                        };
                        ui.label(RichText::new(text).color(TEXT_FAINT));
                    });
                }
            });
    }
}

impl DevTools {
    fn network(&mut self, ui: &mut Ui, monitor: &mut Monitor, tabs: &[TabRow]) {
        // Timing data is polled from the page about once a second.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        let Some(tab) = tabs.iter().find(|t| t.active).map(|t| t.id) else { return };

        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.net_filter).hint_text("Filter URLs").desired_width(160.0).margin(vec2(8.0, 3.0)));
            ui.spacing_mut().item_spacing.x = 2.0;
            if ui.selectable_label(self.net_kind.is_none(), "All").clicked() {
                self.net_kind = None;
            }
            for kind in Kind::ALL {
                if ui.selectable_label(self.net_kind == Some(kind), kind.label()).clicked() {
                    self.net_kind = Some(kind);
                }
            }
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(6.0);
            ui.checkbox(&mut monitor.network.preserve, "Preserve log");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Clear").clicked() {
                    monitor.network.clear(tab);
                    self.net_selected = None;
                }
            });
        });
        ui.add_space(4.0);

        let filter = self.net_filter.to_lowercase();
        let all: Vec<&Request> = monitor.network.for_tab(tab).collect();
        let shown: Vec<&Request> = all
            .iter()
            .copied()
            .filter(|r| self.net_kind.is_none_or(|k| r.kind == k))
            .filter(|r| filter.is_empty() || r.url.to_lowercase().contains(&filter))
            .collect();

        // Summary, like other browsers' status line.
        let transferred: u64 = all.iter().filter_map(|r| r.timing.as_ref()).map(|t| t.transfer).sum();
        let resources: u64 = all.iter().filter_map(|r| r.timing.as_ref()).map(|t| t.decoded).sum();
        let finish = all.iter().filter_map(|r| r.timing.as_ref()).map(|t| t.start_ms + t.duration_ms).fold(0.0, f64::max);
        // Servo currently reports 0 for every size; say so rather than "0 KB".
        let sizes = if transferred == 0 && resources == 0 {
            "sizes not reported by the engine".to_owned()
        } else {
            format!("{} transferred  ·  {} resources", bytes(transferred), bytes(resources))
        };
        let summary = format!("{} / {} requests  ·  {sizes}  ·  finished in {}", shown.len(), all.len(), ms(finish));

        let selected = self.net_selected.and_then(|id| all.iter().find(|r| r.id == id).copied()).cloned();
        if let Some(request) = &selected {
            let mut close = false;
            egui::Panel::right("net-details")
                .resizable(true)
                .default_size(340.0)
                .size_range(240.0..=700.0)
                .frame(egui::Frame::NONE.inner_margin(Margin { left: 10, right: 0, top: 0, bottom: 0 }))
                .show(ui, |ui| close = request_details(ui, request));
            if close {
                self.net_selected = None;
            }
        }

        ui.label(RichText::new(summary).small().color(TEXT_MUTED));
        ui.add_space(2.0);
        if let Some(id) = request_table(ui, &shown, self.net_selected) {
            self.net_selected = if self.net_selected == Some(id) { None } else { Some(id) };
        }
        if all.is_empty() {
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Reload the page (Cmd+R) to record its requests.").color(TEXT_FAINT));
            });
        }
    }
}

fn ms(v: f64) -> String {
    if v >= 1000.0 { format!("{:.2} s", v / 1000.0) } else { format!("{v:.0} ms") }
}

fn kind_color(kind: Kind) -> Color32 {
    match kind {
        Kind::Document => ACCENT,
        Kind::Script => WARN,
        Kind::Style => Color32::from_rgb(0xb0, 0x84, 0xf6),
        Kind::Image => GOOD,
        Kind::Font => Color32::from_rgb(0x5f, 0xc8, 0xd8),
        Kind::Media => ORANGE,
        Kind::Fetch => Color32::from_rgb(0xe8, 0x7a, 0xb0),
        Kind::Other => TEXT_MUTED,
    }
}

/// The request table; returns the id of a clicked row.
fn request_table(ui: &mut Ui, requests: &[&Request], selected: Option<u64>) -> Option<u64> {
    let mut clicked = None;
    let w = ui.available_width();
    // Fixed columns, then the waterfall, then the name takes the rest.
    let cols = [52.0, 64.0, 56.0, 70.0, 64.0];
    let waterfall_w = (w * 0.22).max(90.0);
    let name_w = (w - cols.iter().sum::<f32>() - waterfall_w - 8.0).max(120.0);
    let span = requests
        .iter()
        .filter_map(|r| r.timing.as_ref())
        .map(|t| t.start_ms + t.duration_ms)
        .fold(1.0, f64::max);

    let header_h = 22.0;
    let (header, _) = ui.allocate_exact_size(vec2(w, header_h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(header, 0.0, RAISED.gamma_multiply(0.5));
    let mut x = header.left() + 6.0;
    for (title, width) in [("Name", name_w), ("Method", cols[0]), ("Type", cols[1]), ("Protocol", cols[2]), ("Size", cols[3]), ("Time", cols[4]), ("Waterfall", waterfall_w)] {
        p.text(pos2(x, header.center().y), egui::Align2::LEFT_CENTER, title, theme::font_medium(11.0), TEXT_MUTED);
        x += width;
    }

    let row_h = 22.0;
    egui::ScrollArea::vertical()
        .id_salt("net-rows")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show_rows(ui, row_h, requests.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for i in range {
                let r = requests[i];
                let (row, response) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
                let p = ui.painter();
                if selected == Some(r.id) {
                    p.rect_filled(row, 0.0, ACCENT.gamma_multiply(0.22));
                } else if response.hovered() {
                    p.rect_filled(row, 0.0, RAISED.gamma_multiply(0.8));
                } else if i % 2 == 1 {
                    p.rect_filled(row, 0.0, RAISED.gamma_multiply(0.25));
                }
                let cy = row.center().y;
                let mut x = row.left() + 6.0;
                let cell = |p: &egui::Painter, x: f32, width: f32, text: String, color: Color32, mono: bool| {
                    let clip = Rect::from_min_max(pos2(x, row.top()), pos2(x + width - 8.0, row.bottom()));
                    let font = if mono { egui::FontId::monospace(11.0) } else { theme::font(12.0) };
                    p.with_clip_rect(clip).text(pos2(x, cy), egui::Align2::LEFT_CENTER, text, font, color);
                };
                // Name: kind dot + last path segment.
                p.circle_filled(pos2(x + 3.0, cy), 3.0, kind_color(r.kind));
                cell(p, x + 12.0, name_w - 12.0, r.short_name(), TEXT, false);
                x += name_w;
                cell(p, x, cols[0], r.method.clone(), TEXT_MUTED, false);
                x += cols[0];
                cell(p, x, cols[1], r.kind.label().to_owned(), TEXT_MUTED, false);
                x += cols[1];
                let t = r.timing.as_ref();
                cell(p, x, cols[2], t.map(|t| t.protocol.clone()).unwrap_or_default(), TEXT_FAINT, false);
                x += cols[2];
                let size = match t {
                    None => "pending".to_owned(),
                    Some(t) if t.transfer == 0 && t.decoded > 0 => "(cache)".to_owned(),
                    Some(t) if t.transfer == 0 => "—".to_owned(),
                    Some(t) => bytes(t.transfer),
                };
                cell(p, x, cols[3], size, if t.is_some() { TEXT } else { TEXT_FAINT }, true);
                x += cols[3];
                cell(p, x, cols[4], t.map(|t| ms(t.duration_ms)).unwrap_or_default(), TEXT, true);
                x += cols[4];
                // Waterfall bar on the page's timeline.
                if let Some(t) = t {
                    let track = Rect::from_min_max(pos2(x, row.top() + 6.0), pos2(x + waterfall_w - 10.0, row.bottom() - 6.0));
                    let left = track.left() + track.width() * (t.start_ms / span) as f32;
                    let width = (track.width() * (t.duration_ms / span) as f32).max(2.0);
                    p.rect_filled(Rect::from_min_size(pos2(left, track.top()), vec2(width, track.height())), 2.0, kind_color(r.kind));
                }
                if response.on_hover_text(&r.url).clicked() {
                    clicked = Some(r.id);
                }
            }
        });
    clicked
}

/// Details for the selected request. Returns true if closed.
fn request_details(ui: &mut Ui, r: &Request) -> bool {
    let mut close = false;
    egui::ScrollArea::vertical().id_salt("net-details-scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(r.short_name()).font(theme::font_medium(13.0)).color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").on_hover_text("Close").clicked() {
                    close = true;
                }
            });
        });
        ui.add(egui::Label::new(RichText::new(&r.url).monospace().color(TEXT_MUTED)).wrap().selectable(true));
        ui.add_space(6.0);
        kv(ui, "Method", &r.method);
        kv(ui, "Type", if r.main_frame { "Page (top-level document)" } else { r.kind.label() });
        if let Some(t) = &r.timing {
            if !t.protocol.is_empty() {
                kv(ui, "Protocol", &t.protocol);
            }
            kv(ui, "Initiator", &t.initiator);
            kv(ui, "Transferred", &bytes(t.transfer));
            kv(ui, "Resource size", &bytes(t.decoded));

            ui.add_space(8.0);
            ui.label(RichText::new("Timing").font(theme::font_medium(12.5)).color(TEXT));
            let phases = [
                ("DNS lookup", t.dns_ms, Color32::from_rgb(0x5f, 0xc8, 0xd8)),
                ("Connecting", t.connect_ms, ORANGE),
                ("TLS", t.tls_ms, Color32::from_rgb(0xb0, 0x84, 0xf6)),
                ("Waiting (TTFB)", t.wait_ms, GOOD),
                ("Downloading", t.download_ms, ACCENT),
            ];
            let total = t.duration_ms.max(1.0);
            for (name, value, color) in phases {
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(vec2(110.0, 18.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_min_width(110.0);
                        ui.label(RichText::new(name).small().color(TEXT_MUTED));
                    });
                    let (bar, _) = ui.allocate_exact_size(vec2((ui.available_width() - 70.0).max(40.0), 8.0), Sense::hover());
                    ui.painter().rect_filled(bar, 2.0, BORDER.gamma_multiply(0.5));
                    if let Some(v) = value {
                        let w = (bar.width() * (v / total) as f32).clamp(2.0, bar.width());
                        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(w, bar.height())), 2.0, color);
                    }
                    ui.label(RichText::new(value.map(ms).unwrap_or("—".into())).monospace().small().color(TEXT));
                });
            }
            kv(ui, "Total", &ms(t.duration_ms));
            if t.transfer == 0 && t.decoded == 0 && t.dns_ms.is_none() {
                ui.label(
                    RichText::new("Sizes and phases are hidden for cross-origin requests unless the server sends Timing-Allow-Origin.")
                        .small()
                        .color(TEXT_FAINT),
                );
            }
        } else {
            ui.label(RichText::new("Timing arrives once the request finishes.").small().color(TEXT_FAINT));
        }

        if !r.headers.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Request headers").font(theme::font_medium(12.5)).color(TEXT));
            for (k, v) in &r.headers {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{k}:")).monospace().small().color(TEXT_MUTED));
                    ui.add(egui::Label::new(RichText::new(v).monospace().small().color(TEXT)).wrap());
                });
            }
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new("Status codes and response headers aren't exposed by Servo's embedding API yet.")
                .small()
                .color(TEXT_FAINT),
        );
    });
    close
}

fn level_filter_name(level: Level) -> &'static str {
    match level {
        Level::Debug => "All levels",
        Level::Log | Level::Info => "Default levels",
        Level::Warn => "Warnings & errors",
        Level::Error => "Errors only",
    }
}

/// One console message: level icon, message, and right-aligned metadata.
fn console_row(ui: &mut Ui, level: Level, message: &str, age: &str, source: Option<&str>) {
    let (bg, fg) = match level {
        Level::Error => (BAD.gamma_multiply(0.09), Color32::from_rgb(0xff, 0xa4, 0xa6)),
        Level::Warn => (WARN.gamma_multiply(0.08), Color32::from_rgb(0xf3, 0xd2, 0x8c)),
        Level::Debug => (Color32::TRANSPARENT, TEXT_MUTED),
        Level::Log | Level::Info => (Color32::TRANSPARENT, TEXT),
    };
    let response = egui::Frame::NONE
        .fill(bg)
        .inner_margin(Margin { left: 6, right: 8, top: 4, bottom: 4 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (icon, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                level_icon(ui.painter(), icon.center(), level);
                let meta = match source {
                    Some(tab) => format!("{}  ·  {age}", truncate(tab, 22)),
                    None => age.to_owned(),
                };
                let meta_width = if source.is_some() { 170.0 } else { 40.0 };
                ui.allocate_ui(vec2((ui.available_width() - meta_width).max(80.0), 0.0), |ui| {
                    ui.add(egui::Label::new(RichText::new(message).monospace().color(fg)).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.label(RichText::new(meta).small().color(TEXT_FAINT));
                });
            });
        })
        .response;
    let r = response.rect;
    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, BORDER.gamma_multiply(0.6)));
}

fn level_icon(p: &egui::Painter, c: Pos2, level: Level) {
    match level {
        Level::Error => {
            p.circle_filled(c, 5.5, BAD);
            let d = 2.2;
            let s = Stroke::new(1.3, Color32::from_rgb(0x2a, 0x10, 0x12));
            p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], s);
            p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], s);
        },
        Level::Warn => {
            let pts = vec![c + vec2(0.0, -5.5), c + vec2(6.0, 5.0), c + vec2(-6.0, 5.0)];
            p.add(egui::Shape::convex_polygon(pts, WARN, Stroke::NONE));
            let dark = Color32::from_rgb(0x30, 0x24, 0x08);
            p.line_segment([c + vec2(0.0, -1.8), c + vec2(0.0, 1.6)], Stroke::new(1.3, dark));
            p.circle_filled(c + vec2(0.0, 3.3), 0.8, dark);
        },
        Level::Info => {
            p.circle_stroke(c, 5.0, Stroke::new(1.2, ACCENT));
            p.line_segment([c + vec2(0.0, -0.5), c + vec2(0.0, 2.8)], Stroke::new(1.2, ACCENT));
            p.circle_filled(c + vec2(0.0, -2.6), 0.8, ACCENT);
        },
        Level::Log | Level::Debug => {},
    }
}

/// A section tab in the DevTools header. Returns true when clicked.
fn header_tab(ui: &mut Ui, name: &str, selected: bool, enabled: bool, (errors, warnings): (usize, usize)) -> bool {
    let font = if selected { theme::font_medium(12.5) } else { theme::font(12.5) };
    let color = match (enabled, selected) {
        (false, _) => TEXT_FAINT.gamma_multiply(0.7),
        (true, true) => TEXT,
        (true, false) => TEXT_MUTED,
    };
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, color);
    let badges: Vec<(String, Color32)> = [(errors, BAD), (warnings, WARN)]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, c)| (if n > 99 { "99+".to_owned() } else { n.to_string() }, c))
        .collect();
    let badge_width = |t: &str| 10.0 + 6.5 * t.len() as f32;
    let badges_width: f32 = badges.iter().map(|(t, _)| badge_width(t) + 4.0).sum();
    let width = galley.size().x + 20.0 + badges_width;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), sense);
    let p = ui.painter();
    if enabled && response.hovered() && !selected {
        p.rect_filled(rect.shrink2(vec2(0.0, 3.0)), 6.0, RAISED.gamma_multiply(0.7));
    }
    let text_pos = pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0);
    let mut x = text_pos.x + galley.size().x + 6.0;
    p.galley(text_pos, galley, color);
    for (text, c) in badges {
        let w = badge_width(&text);
        let r = Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(w, 16.0));
        p.rect_filled(r, 8.0, c.gamma_multiply(0.22));
        p.text(r.center(), egui::Align2::CENTER_CENTER, text, theme::font_medium(10.5), c);
        x += w + 4.0;
    }
    if selected {
        let line = Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 1.0), pos2(rect.right() - 6.0, rect.bottom() + 1.0));
        p.rect_filled(line, 1.0, ACCENT);
    }
    if !enabled {
        response.on_hover_text("Network inspector: coming in Stage 8");
        return false;
    }
    response.clicked()
}

fn small_icon_button(ui: &mut Ui, tip: &str, paint: impl FnOnce(&egui::Painter, Pos2, Color32)) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter().rect_filled(rect, 6.0, RAISED);
    }
    paint(ui.painter(), rect.center(), if hovered { TEXT } else { TEXT_MUTED });
    response.on_hover_text(tip).clicked()
}

/// A rounded card on the panel surface.
fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(RAISED.gamma_multiply(0.55))
        .stroke(Stroke::new(1.0, BORDER.gamma_multiply(0.7)))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn card_title(ui: &mut Ui, title: &str, right: Option<String>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(theme::font_medium(12.5)).color(TEXT));
        if let Some(right) = right {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(right).small().color(TEXT_MUTED));
            });
        }
    });
}

fn performance(ui: &mut Ui, monitor: &Monitor, tabs: &[TabRow], now: Instant) {
    let latest = monitor.samples.latest();
    let background = tabs.iter().filter(|t| !t.active).count();

    let mut stats: Vec<(&str, String, String)> = vec![
        ("Memory", latest.map(|s| bytes(s.resident_bytes)).unwrap_or("…".into()), "whole browser".into()),
        ("CPU", latest.map(|s| format!("{:.1}%", s.cpu_percent)).unwrap_or("…".into()), "100% = one core".into()),
    ];
    // Watts where the OS reports energy (Apple Silicon); otherwise wakeups,
    // the main battery cost a page can cause on Intel Macs.
    stats.push(match monitor.power_watts {
        Some(w) => ("Power", format!("{w:.2} W"), "energy use".into()),
        None => (
            "Wakeups",
            monitor.wakeups_per_sec.map(|w| format!("{w:.0}/s")).unwrap_or("…".into()),
            "CPU wakeups (battery)".into(),
        ),
    });
    stats.push(("GPU", monitor.gpu_percent.map(|g| format!("{g:.1}%")).unwrap_or("n/a".into()), "GPU busy time".into()));
    stats.push(("Tabs", tabs.len().to_string(), format!("{background} in background")));
    stats.push((
        "Threads",
        latest.and_then(|s| s.threads).map(|t| t.to_string()).unwrap_or("n/a".into()),
        latest
            .map(|s| format!("{} process{}", s.process_count, if s.process_count == 1 { "" } else { "es" }))
            .unwrap_or_default(),
    ));

    // As many cards per row as fit, at least 130 points wide each.
    let gap = 8.0;
    let per_row = ((ui.available_width() + gap) / (130.0 + gap)).floor().clamp(2.0, 6.0) as usize;
    let width = (ui.available_width() - gap * (per_row as f32 - 1.0)) / per_row as f32;
    for chunk in stats.chunks(per_row) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (label, value, hint) in chunk {
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    stat_card(ui, label, value, hint)
                });
            }
        });
        ui.add_space(gap - ui.spacing().item_spacing.y);
    }

    let mem: Vec<f32> = monitor.samples.iter().map(|s| s.resident_bytes as f32).collect();
    let cpu: Vec<f32> = monitor.samples.iter().map(|s| s.cpu_percent).collect();
    let peak = monitor.samples.peak_resident_bytes().map(bytes).unwrap_or_default();
    let now_mem = latest.map(|s| bytes(s.resident_bytes)).unwrap_or_default();
    let now_cpu = latest.map(|s| format!("{:.0}%", s.cpu_percent)).unwrap_or_default();
    let avg_cpu = monitor.samples.average_cpu_percent().unwrap_or(0.0);
    let chart = |ui: &mut Ui, which: usize| {
        card(ui, |ui| {
            if which == 0 {
                card_title(ui, "Memory", Some(format!("now {now_mem} · peak {peak} · last 2 min")));
                line_chart(ui, &mem, ACCENT, 0.0, |v| bytes(v as u64));
            } else {
                card_title(ui, "CPU", Some(format!("now {now_cpu} · avg {avg_cpu:.1}% · last 2 min")));
                line_chart(ui, &cpu, ORANGE, 100.0, |v| format!("{v:.0}%"));
            }
        });
    };
    if ui.available_width() > 640.0 {
        ui.columns(2, |cols| {
            chart(&mut cols[0], 0);
            chart(&mut cols[1], 1);
        });
    } else {
        chart(ui, 0);
        ui.add_space(gap);
        chart(ui, 1);
    }
    ui.add_space(gap);
    card(ui, |ui| frame_timing(ui, monitor, tabs.iter().find(|t| t.active), now));
}

fn stat_card(ui: &mut Ui, label: &str, value: &str, hint: &str) {
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add(egui::Label::new(RichText::new(label).small().color(TEXT_MUTED)).truncate());
        ui.add(egui::Label::new(RichText::new(value).font(theme::font_medium(20.0)).color(TEXT)).truncate());
        ui.add(egui::Label::new(RichText::new(hint).small().color(TEXT_FAINT)).truncate());
    });
}

fn memory(ui: &mut Ui, monitor: &Monitor, tabs: &[TabRow], now: Instant, actions: &mut Vec<DevToolsAction>) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Memory by tab").font(theme::font_medium(12.5)).color(TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if monitor.memory_report_pending { "Measuring…" } else { "Measure now" };
                if ui
                    .add_enabled(!monitor.memory_report_pending, egui::Button::new(label).small())
                    .on_hover_text("Ask the engine for a per-page memory report")
                    .clicked()
                {
                    actions.push(DevToolsAction::MeasureMemory);
                }
                if let Some(t) = monitor.memory.as_ref().and_then(|m| m.taken_at) {
                    ui.label(
                        RichText::new(format!("updated {} ago", ago(now.saturating_duration_since(t))))
                            .small()
                            .color(TEXT_FAINT),
                    );
                }
            });
        });
        ui.add_space(6.0);

        let per_tab: Vec<Option<u64>> = tabs
            .iter()
            .map(|t| monitor.memory.as_ref().and_then(|m| t.url.as_ref().and_then(|u| m.per_url.get(u).copied())))
            .collect();
        let max = per_tab.iter().flatten().copied().max().unwrap_or(1).max(1);

        for (i, tab) in tabs.iter().enumerate() {
            let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            let close = Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), vec2(20.0, 20.0));
            let close_resp = ui.interact(close, ui.scope_id().with(("mem-close", tab.id)), Sense::click());
            let hovered = response.hovered() || close_resp.hovered();
            let p = ui.painter();
            if hovered {
                p.rect_filled(row, 6.0, RAISED);
            }
            // Title.
            let (state_text, state_color) = state_label(monitor.state_of(tab.id, now), tab.loading);
            let title_w = (row.width() * 0.42).max(120.0);
            let title_font = if tab.active { theme::font_medium(12.5) } else { theme::font(12.5) };
            let clip = Rect::from_min_max(pos2(row.left() + 8.0, row.top()), pos2(row.left() + title_w, row.bottom()));
            p.with_clip_rect(clip)
                .text(pos2(clip.left(), row.center().y), egui::Align2::LEFT_CENTER, &tab.label, title_font, TEXT);
            // State: dot + text.
            let sx = row.left() + title_w + 12.0;
            p.circle_filled(pos2(sx + 3.0, row.center().y), 3.0, state_color);
            p.text(pos2(sx + 11.0, row.center().y), egui::Align2::LEFT_CENTER, state_text, theme::font(11.5), TEXT_MUTED);
            // Memory with a proportional bar before the number.
            let number_right = row.right() - 34.0;
            let track = Rect::from_min_max(
                pos2(sx + 130.0, row.center().y - 3.0),
                pos2(number_right - 64.0, row.center().y + 3.0),
            );
            if track.width() > 16.0 {
                p.rect_filled(track, 3.0, BORDER.gamma_multiply(0.6));
                if let Some(b) = per_tab[i] {
                    let w = track.width() * (b as f32 / max as f32).clamp(0.02, 1.0);
                    p.rect_filled(Rect::from_min_size(track.min, vec2(w, track.height())), 3.0, ACCENT.gamma_multiply(0.85));
                }
            }
            let text = per_tab[i].map(bytes).unwrap_or("—".into());
            p.text(pos2(number_right, row.center().y), egui::Align2::RIGHT_CENTER, text, egui::FontId::monospace(11.5), TEXT);
            // On hover: unload (background tabs) and close.
            let unload = Rect::from_min_size(pos2(number_right - 64.0 - 62.0, row.center().y - 10.0), vec2(56.0, 20.0));
            let can_unload = !tab.active && monitor.state_of(tab.id, now) != ActivityState::Discarded;
            let unload_resp = ui.interact(unload, ui.scope_id().with(("mem-unload", tab.id)), Sense::click());
            if (hovered || unload_resp.hovered()) && can_unload && unload.left() > sx + 120.0 {
                let p = ui.painter();
                p.rect_filled(unload, 6.0, if unload_resp.hovered() { BORDER } else { theme::SURFACE });
                p.text(unload.center(), egui::Align2::CENTER_CENTER, "Unload", theme::font(11.0), TEXT);
                if unload_resp.on_hover_text("Free this tab's memory; it reloads when you open it").clicked() {
                    actions.push(DevToolsAction::DiscardTab(i));
                }
            }
            let p = ui.painter();
            // Close button on hover.
            if hovered {
                let col = if close_resp.hovered() { TEXT } else { TEXT_FAINT };
                if close_resp.hovered() {
                    p.rect_filled(close, 10.0, BORDER);
                }
                let c = close.center();
                let d = 3.5;
                p.line_segment([c + vec2(-d, -d), c + vec2(d, d)], Stroke::new(1.3, col));
                p.line_segment([c + vec2(-d, d), c + vec2(d, -d)], Stroke::new(1.3, col));
            }
            if close_resp.on_hover_text("Close tab").clicked() {
                actions.push(DevToolsAction::CloseTab(i));
            } else if response.on_hover_text(tab.url.as_deref().unwrap_or("")).clicked() {
                actions.push(DevToolsAction::ActivateTab(i));
            }
        }
    });

    ui.add_space(8.0);
    if let Some(mem) = &monitor.memory {
        card(ui, |ui| {
            card_title(ui, "Engine heap", None);
            kv(ui, "Measured", &bytes(mem.total));
            kv(ui, "Shared (not tied to a tab)", &bytes(mem.unattributed));
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Per-tab numbers count each page's DOM, JavaScript and layout memory. Shared memory \
                     covers caches, fonts and iframes. The total on the Performance tab is larger because \
                     it also includes the GPU, the network stack and the browser itself.",
                )
                .small()
                .color(TEXT_FAINT),
            );
        });
    }
}

/// Key/value row: fixed key column, value left-aligned beside it.
fn kv(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        let key_width = (ui.available_width() * 0.4).clamp(90.0, 190.0);
        ui.allocate_ui_with_layout(vec2(key_width, 18.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(key_width);
            ui.label(RichText::new(key).color(TEXT_MUTED));
        });
        ui.add(egui::Label::new(RichText::new(value).color(TEXT)).wrap());
    });
}

fn graphics_section(ui: &mut Ui, g: &GraphicsInfo) {
    if ui.available_width() > 640.0 {
        ui.columns(2, |cols| {
            gpu_card(&mut cols[0], g);
            apis_card(&mut cols[1], g);
        });
    } else {
        gpu_card(ui, g);
        ui.add_space(8.0);
        apis_card(ui, g);
    }
}

fn gpu_card(ui: &mut Ui, g: &GraphicsInfo) {
    card(ui, |ui| {
        card_title(ui, "GPU", None);
        ui.add_space(2.0);
        kv(ui, "Renderer", &g.renderer);
        kv(ui, "Vendor", &g.vendor);
        kv(ui, "OpenGL", &g.gl_version);
        kv(ui, "GLSL", &g.glsl_version);
    });
}

fn apis_card(ui: &mut Ui, g: &GraphicsInfo) {
    card(ui, |ui| {
        card_title(ui, "Web graphics APIs", None);
        ui.add_space(2.0);
        for (name, on, note) in [
            ("WebGL 1", g.webgl, ""),
            ("WebGL 2", g.webgl2, ""),
            ("WebGPU", g.webgpu, "experimental in Servo"),
        ] {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(vec2(90.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(90.0);
                    ui.label(RichText::new(name).color(TEXT_MUTED));
                });
                pill(ui, if on { "Available" } else { "Disabled" }, if on { GOOD } else { TEXT_FAINT });
                if !note.is_empty() {
                    ui.label(RichText::new(note).small().color(TEXT_FAINT));
                }
            });
        }
    });
}

fn pill(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::font_medium(11.0), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(14.0, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, color.gamma_multiply(0.16));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

fn frame_timing(ui: &mut Ui, monitor: &Monitor, tab: Option<&TabRow>, now: Instant) {
    let f = &monitor.frames;
    let id = tab.map_or(0, |t| t.id);
    let fmt = |v: Option<f32>| v.map(|ms| format!("{ms:.1} ms")).unwrap_or("—".into());
    let title = match tab {
        Some(t) => format!("Frame timing · {}", truncate(&t.label, 40)),
        None => "Frame timing".to_owned(),
    };
    card_title(ui, &title, Some(format!("{} page frames in the last second", f.page_fps(id, now))));
    ui.horizontal(|ui| {
        for (k, v) in [
            ("p50", fmt(f.percentile_ms(id, 50.0))),
            ("p95", fmt(f.percentile_ms(id, 95.0))),
            ("max", fmt(f.percentile_ms(id, 100.0))),
        ] {
            ui.label(RichText::new(k).small().color(TEXT_FAINT));
            ui.label(RichText::new(v).monospace().color(TEXT));
            ui.add_space(10.0);
        }
    });
    ui.add_space(4.0);

    // One bar per frame, coloured by how much of the 60 fps budget it used.
    // Chrome-only repaints (no new page content) are drawn faded.
    let frames = f.recent(id);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, theme::FIELD);
    let budget = 16.7f32;
    let max = frames.iter().map(|fr| fr.draw_ms).fold(budget * 1.5, f32::max);
    let n = frames.len();
    let slot = rect.width() / 240f32.max(n as f32);
    for (i, fr) in frames.iter().enumerate() {
        let h = ((rect.height() - 4.0) * (fr.draw_ms / max).min(1.0)).max(1.0);
        let x = rect.right() - (n - i) as f32 * slot;
        let color = if fr.draw_ms > budget {
            BAD
        } else if fr.draw_ms > budget * 0.6 {
            WARN
        } else {
            GOOD
        };
        let alpha = if fr.page { 0.9 } else { 0.3 };
        p.rect_filled(
            Rect::from_min_max(pos2(x, rect.bottom() - 2.0 - h), pos2(x + (slot - 1.0).max(1.0), rect.bottom() - 2.0)),
            0.0,
            color.gamma_multiply(alpha),
        );
    }
    let y = rect.bottom() - 2.0 - (rect.height() - 4.0) * (budget / max);
    dashed_hline(&p, rect.left()..=rect.right(), y, Stroke::new(1.0, TEXT_FAINT));
    p.text(pos2(rect.left() + 4.0, y - 2.0), egui::Align2::LEFT_BOTTOM, "16.7 ms (60 fps)", theme::font(10.0), TEXT_FAINT);
    if n == 0 {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, "no frames drawn for this tab yet", theme::font(11.0), TEXT_FAINT);
    }
    ui.add_space(2.0);
    ui.label(
        RichText::new(
            "Follows the current tab. Solid bars are new page frames; faded bars are browser-only \
             repaints. Nothing is drawn while a page is idle.",
        )
        .small()
        .color(TEXT_FAINT),
    );
}

fn dashed_hline(p: &egui::Painter, x: std::ops::RangeInclusive<f32>, y: f32, stroke: Stroke) {
    let mut a = *x.start();
    while a < *x.end() {
        let b = (a + 4.0).min(*x.end());
        p.line_segment([pos2(a, y), pos2(b, y)], stroke);
        a += 7.0;
    }
}

/// A filled line chart over a fixed two-minute window, with light gridlines,
/// the scale's top value and the latest value.
/// `floor_max` sets a minimum top of scale (e.g. 100 for %).
fn line_chart(ui: &mut Ui, values: &[f32], color: Color32, floor_max: f32, label: impl Fn(f32) -> String) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let p = ui.painter_at(rect);
    for i in 1..4 {
        let y = rect.top() + rect.height() * i as f32 / 4.0;
        p.hline(rect.x_range(), y, Stroke::new(1.0, BORDER.gamma_multiply(0.45)));
    }
    if values.len() < 2 {
        p.text(rect.center(), egui::Align2::CENTER_CENTER, "collecting…", theme::font(11.0), TEXT_FAINT);
        return;
    }
    let top = values.iter().copied().fold(floor_max, f32::max).max(f32::EPSILON);
    // Percent scales round up to whole cores (100%, 200%, ...).
    let max = if floor_max > 0.0 { (top / floor_max).ceil() * floor_max } else { top * 1.15 };
    // Newest point at the right edge; 120 samples span the width.
    let span = 120.0f32.max(values.len() as f32 - 1.0);
    let last = values.len() as f32 - 1.0;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pos2(
                rect.right() - rect.width() * (last - i as f32) / span,
                rect.bottom() - 2.0 - (rect.height() - 6.0) * (v / max),
            )
        })
        .collect();
    // Fill as vertical strips (the area under a line isn't convex).
    let mut mesh = egui::Mesh::default();
    for (i, pt) in points.iter().enumerate() {
        mesh.colored_vertex(*pt, color.gamma_multiply(0.2));
        mesh.colored_vertex(pos2(pt.x, rect.bottom()), color.gamma_multiply(0.02));
        if i > 0 {
            let k = i as u32 * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    p.add(mesh);
    p.add(egui::Shape::line(points.clone(), Stroke::new(1.6, color)));
    if let Some(end) = points.last() {
        p.circle_filled(*end, 2.5, color);
    }
    p.text(rect.left_top() + vec2(2.0, 1.0), egui::Align2::LEFT_TOP, label(max), theme::font(10.0), TEXT_FAINT);
}

fn state_label(state: ActivityState, loading: bool) -> (&'static str, Color32) {
    if loading {
        return ("Loading", WARN);
    }
    match state {
        ActivityState::Active => ("Active", GOOD),
        ActivityState::BackgroundBusy => ("Busy in background", ORANGE),
        ActivityState::Background => ("Background", ACCENT),
        ActivityState::Inactive => ("Idle", TEXT_FAINT),
        ActivityState::Discarded => ("Discarded", TEXT_FAINT),
    }
}

pub fn bytes(b: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let b = b as f64;
    if b >= 1024.0 * MB {
        format!("{:.2} GB", b / (1024.0 * MB))
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

fn ago(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else {
        format!("{}h", s / 3600)
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(bytes(512 * 1024), "512 KB");
        assert_eq!(bytes(300 * 1024 * 1024), "300 MB");
        assert_eq!(bytes(3 * 1024 * 1024 * 1024 / 2), "1.50 GB");
        assert_eq!(truncate("hello world", 6), "hello…");
        assert_eq!(truncate("hi", 6), "hi");
        assert_eq!(ago(std::time::Duration::from_secs(125)), "2m");
    }
}
