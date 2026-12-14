//! Tab bar: status dot, title, close button, drag to reorder.
use egui::{Align2, FontId, Pos2, Rect, Sense, Vec2};

use super::GraphitApp;
use crate::tab::TabStatus;
use crate::theme::{self, GRAPHIT};

pub fn status_color(s: &TabStatus) -> egui::Color32 {
    match s {
        TabStatus::Connected => GRAPHIT.ok,
        TabStatus::Connecting => GRAPHIT.warn,
        TabStatus::Disconnected(_) => theme::DANGER,
    }
}

pub fn show(app: &mut GraphitApp, ui: &mut egui::Ui) {
    let bar = ui.max_rect();
    let mut x = bar.min.x + 10.0;
    let h = 30.0;
    let y = bar.max.y - h;
    let mut close = None;
    let mut activate = None;
    let mut rects = Vec::new();
    let mut dragging = None;
    for (i, tab) in app.tabs.iter().enumerate() {
        let title = tab.title.clone();
        let font = FontId::proportional(12.5);
        let tw = ui.fonts_mut(|f| {
            f.layout_no_wrap(title.clone(), font.clone(), GRAPHIT.ink)
                .size()
                .x
        });
        let w = (tw + 52.0).clamp(90.0, 220.0);
        let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let resp = ui.interact(
            rect,
            egui::Id::unique(("tab", tab.id)),
            Sense::click_and_drag(),
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title.as_str()));
        let active = i == app.active;
        let p = ui.painter();
        if active {
            p.rect_filled(
                rect,
                egui::CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                },
                GRAPHIT.term,
            );
        } else if resp.hovered() {
            p.rect_filled(rect.shrink2(Vec2::new(0.0, 3.0)), 8.0, GRAPHIT.field);
        }
        p.circle_filled(
            Pos2::new(rect.min.x + 14.0, rect.center().y),
            3.5,
            status_color(&tab.status),
        );
        let ink = if active { GRAPHIT.ink } else { GRAPHIT.mute };
        p.with_clip_rect(rect.shrink(2.0)).text(
            Pos2::new(rect.min.x + 25.0, rect.center().y),
            Align2::LEFT_CENTER,
            &title,
            font,
            ink,
        );
        let xr = Rect::from_center_size(
            Pos2::new(rect.max.x - 14.0, rect.center().y),
            Vec2::splat(16.0),
        );
        let xresp = ui.interact(xr, egui::Id::unique(("tabx", tab.id)), Sense::click());
        let xcol = if xresp.hovered() {
            GRAPHIT.ink
        } else {
            GRAPHIT.mute.gamma_multiply(0.7)
        };
        ui.painter().text(
            xr.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::proportional(14.0),
            xcol,
        );
        if xresp.clicked() || resp.middle_clicked() {
            close = Some(i);
        } else if resp.clicked() || resp.drag_started() {
            activate = Some(i);
        }
        if resp.dragged() {
            dragging = Some(i);
        }
        rects.push(rect);
        x += w + 4.0;
    }
    let plus = Rect::from_min_size(Pos2::new(x + 2.0, y + 3.0), Vec2::splat(24.0));
    let presp = ui.interact(plus, egui::Id::unique("tab_plus"), Sense::click());
    presp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, rust_i18n::t!("tabs.new"))
    });
    if presp.hovered() {
        ui.painter().rect_filled(plus, 6.0, GRAPHIT.field);
    }
    ui.painter().text(
        plus.center(),
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(16.0),
        GRAPHIT.mute,
    );
    if presp.clicked() {
        app.palette_open = true;
    }
    // Files panel toggle at the right end.
    let tog = Rect::from_min_size(Pos2::new(bar.max.x - 34.0, y + 3.0), Vec2::splat(24.0));
    let tresp = ui.interact(tog, egui::Id::unique("files_toggle"), Sense::click());
    let toggle_label = rust_i18n::t!("tabs.toggle_files");
    tresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &*toggle_label));
    let tresp = tresp.on_hover_text(&*toggle_label);
    if tresp.hovered() {
        ui.painter().rect_filled(tog, 6.0, GRAPHIT.field);
    }
    let col = if app.settings.files_visible {
        GRAPHIT.accent
    } else {
        GRAPHIT.mute
    };
    let body = Rect::from_center_size(tog.center() + Vec2::new(0.0, 1.0), Vec2::new(14.0, 10.0));
    ui.painter().rect_stroke(
        body,
        2.0,
        egui::Stroke::new(1.4, col),
        egui::StrokeKind::Inside,
    );
    ui.painter().rect_filled(
        Rect::from_min_size(body.min - Vec2::new(0.0, 2.5), Vec2::new(6.0, 3.0)),
        1.0,
        col,
    );
    if tresp.clicked() {
        app.settings.files_visible = !app.settings.files_visible;
    }
    if let (Some(from), Some(pos)) = (dragging, ui.ctx().pointer_interact_pos()) {
        if let Some(to) = rects
            .iter()
            .position(|r| pos.x >= r.min.x && pos.x <= r.max.x)
        {
            if to != from {
                let t = app.tabs.remove(from);
                app.tabs.insert(to, t);
                app.active = to;
            }
        }
    }
    if let Some(i) = activate {
        app.active = i;
    }
    if let Some(i) = close {
        app.close_tab(i);
    }
}
