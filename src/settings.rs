//! Settings panel (Cmd+,), PRD FR-07: homepage, search engine, startup
//! behaviour, memory saver, clearing history.

use browser_storage::{Preferences, StartupBehavior};
use egui::{Align, Color32, Layout, RichText, Stroke, Ui, vec2};

use crate::theme::{self, BORDER, TEXT, TEXT_FAINT, TEXT_MUTED};

/// Built-in search engines: (name, search URL taking `q`).
pub const SEARCH_ENGINES: [(&str, &str); 4] = [
    ("Google", "https://www.google.com/search"),
    ("DuckDuckGo", "https://duckduckgo.com/"),
    ("Bing", "https://www.bing.com/search"),
    ("Brave Search", "https://search.brave.com/search"),
];

/// Display name for a search URL ("Custom" if it isn't a built-in one).
pub fn search_engine_name(url: &str) -> &'static str {
    SEARCH_ENGINES.iter().find(|(_, u)| *u == url).map_or("your search engine", |(n, _)| n)
}

pub enum SettingsAction {
    Save(Preferences),
    ClearHistory,
}

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    /// Edited copy; applied on Save.
    draft: Option<Preferences>,
    confirm_clear: bool,
    history_cleared: bool,
}

impl Settings {
    pub fn toggle(&mut self, current: &Preferences) {
        self.open = !self.open;
        self.draft = self.open.then(|| current.clone());
        self.confirm_clear = false;
        self.history_cleared = false;
    }

    /// Draws the panel when open; returns its screen rect (it overlaps the page).
    pub fn ui(&mut self, ctx: &egui::Context, actions: &mut Vec<SettingsAction>) -> Option<egui::Rect> {
        if !self.open {
            return None;
        }
        let Some(mut draft) = self.draft.take() else {
            self.open = false;
            return None;
        };
        let mut close = false;
        let response = egui::Window::new("Settings")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 110.0))
            .fixed_size(vec2(460.0, 0.0))
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(14)
                    .shadow(egui::Shadow { offset: [0, 12], blur: 36, spread: 0, color: Color32::from_black_alpha(130) })
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Settings").font(theme::font_medium(18.0)).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("Cmd+,").small().color(TEXT_FAINT));
                    });
                });
                ui.add_space(12.0);

                section(ui, "Search engine");
                egui::ComboBox::from_id_salt("search-engine")
                    .selected_text(search_engine_name(&draft.search_url))
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for (name, url) in SEARCH_ENGINES {
                            ui.selectable_value(&mut draft.search_url, url.to_owned(), name);
                        }
                    });
                ui.label(RichText::new("Used when you type something that isn't a web address.").small().color(TEXT_FAINT));

                section(ui, "Homepage");
                ui.add(egui::TextEdit::singleline(&mut draft.homepage).desired_width(f32::INFINITY).margin(vec2(8.0, 5.0)));

                section(ui, "On startup");
                ui.radio_value(&mut draft.startup, StartupBehavior::RestoreSession, "Reopen the tabs from last time");
                ui.radio_value(&mut draft.startup, StartupBehavior::Homepage, "Open the homepage");
                ui.radio_value(&mut draft.startup, StartupBehavior::Blank, "Open a new tab");

                section(ui, "Memory saver");
                ui.checkbox(&mut draft.memory_saver, "Free memory from tabs you haven't used in a while");
                ui.add_enabled_ui(draft.memory_saver, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("After").color(TEXT_MUTED));
                        ui.add(egui::DragValue::new(&mut draft.discard_after_minutes).range(5..=240).suffix(" min"));
                        ui.label(RichText::new("in the background").color(TEXT_MUTED));
                    });
                });
                ui.label(RichText::new("Takes effect once background tab policies land (Stage 6).").small().color(TEXT_FAINT));

                section(ui, "Privacy");
                ui.horizontal(|ui| {
                    if self.history_cleared {
                        ui.label(RichText::new("History cleared.").color(theme::GOOD));
                    } else if self.confirm_clear {
                        if ui.button(RichText::new("Click again to clear all history").color(theme::BAD)).clicked() {
                            actions.push(SettingsAction::ClearHistory);
                            self.history_cleared = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_clear = false;
                        }
                    } else if ui.button("Clear browsing history").clicked() {
                        self.confirm_clear = true;
                    }
                });

                ui.add_space(18.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let save = egui::Button::new(RichText::new("Save").color(Color32::WHITE)).fill(theme::ACCENT.gamma_multiply(0.75));
                    if ui.add(save).clicked() {
                        if draft.homepage.trim().is_empty() {
                            draft.homepage = Preferences::default().homepage;
                        }
                        actions.push(SettingsAction::Save(draft.clone()));
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if close {
            self.open = false;
        } else {
            self.draft = Some(draft);
        }
        response.map(|r| r.response.rect)
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(title).font(theme::font_medium(13.0)).color(TEXT));
    ui.add_space(2.0);
}
