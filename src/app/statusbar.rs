//! Bottom status line.
use egui::RichText;
use rust_i18n::t;

use super::GraphitApp;
use super::tabbar::status_color;
use crate::tab::TabStatus;
use crate::theme::GRAPHIT;

pub fn show(app: &mut GraphitApp, ui: &mut egui::Ui) {
    ui.horizontal_centered(|ui| {
        ui.add_space(12.0);
        ui.spacing_mut().item_spacing.x = 16.0;
        let small = |t: String| RichText::new(t).size(11.5).color(GRAPHIT.mute);
        let Some(tab) = app.tabs.get(app.active) else {
            ui.label(small(t!("status.not_connected").into_owned()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                language_menu(app, ui);
                update_link(app, ui);
            });
            return;
        };
        let state = match &tab.status {
            TabStatus::Connected => t!("status.connected"),
            TabStatus::Connecting => t!("status.connecting"),
            TabStatus::Disconnected(_) => t!("status.disconnected"),
        };
        ui.label(
            RichText::new(state)
                .size(11.5)
                .color(status_color(&tab.status)),
        );
        if let Some(info) = &tab.info {
            ui.label(small(format!("SSH-2 · {}", info.key_type)));
            if info.hops > 1 {
                ui.label(small(t!("status.hops", count = info.hops - 1).into_owned()));
            }
        }
        if let Some(l) = tab.latency {
            ui.label(small(format!("{} ms", l.as_millis())));
        }
        let size = tab.term.lock().map(|t| t.size()).ok();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(12.0);
            language_menu(app, ui);
            if let Some(s) = size {
                ui.label(small(format!("UTF-8 · {}×{}", s.cols, s.rows)));
            }
            update_link(app, ui);
        });
    });
}

/// `EN` / `DE`: a menu to pick the language (automatic, English, Deutsch).
fn language_menu(app: &mut GraphitApp, ui: &mut egui::Ui) {
    use crate::i18n::Language;
    let code = crate::i18n::current().to_uppercase();
    let mut pick = None;
    ui.menu_button(RichText::new(code).size(11.5).color(GRAPHIT.mute), |ui| {
        for l in [Language::Auto, Language::En, Language::De] {
            let name = super::palette::language_name(l);
            if ui.radio(app.settings.language == l, name).clicked() {
                pick = Some(l);
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(t!("status.language_hint"));
    if let Some(l) = pick {
        app.set_language(l);
    }
}

/// "Update x.y.z available": opens the release page in the browser.
fn update_link(app: &GraphitApp, ui: &mut egui::Ui) {
    let Some(rel) = &app.update_available else {
        return;
    };
    let r = ui
        .add(
            egui::Button::new(
                RichText::new(t!("status.update", version = rel.version))
                    .size(11.5)
                    .color(GRAPHIT.accent),
            )
            .frame(false),
        )
        .on_hover_text(t!("status.update_hint"));
    if r.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(rel.url.clone()));
    }
}
