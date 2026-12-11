//! Bottom status line.
use egui::RichText;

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
            ui.label(small("Nicht verbunden".into()));
            return;
        };
        let state = match &tab.status {
            TabStatus::Connected => "● Verbunden",
            TabStatus::Connecting => "● Verbinde …",
            TabStatus::Disconnected(_) => "● Getrennt",
        };
        ui.label(
            RichText::new(state)
                .size(11.5)
                .color(status_color(&tab.status)),
        );
        if let Some(info) = &tab.info {
            ui.label(small(format!("SSH-2 · {}", info.key_type)));
            if info.hops > 1 {
                ui.label(small(format!("über {} Sprünge", info.hops - 1)));
            }
        }
        if let Some(l) = tab.latency {
            ui.label(small(format!("{} ms", l.as_millis())));
        }
        let size = tab.term.lock().map(|t| t.size()).ok();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(12.0);
            if let Some(s) = size {
                ui.label(small(format!("UTF-8 · {}×{}", s.cols, s.rows)));
            }
        });
    });
}
