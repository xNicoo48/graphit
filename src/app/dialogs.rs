//! Prompts from connection tasks (host key, password, passphrase,
//! keyboard-interactive) and short-lived toasts.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{CornerRadius, Frame, Margin, RichText, Stroke};

use super::sidebar::modal_frame;
use crate::ssh::prompt::{PromptRequest, SecretAnswer};
use crate::theme::{self, GRAPHIT, ON_ACCENT};

const TOAST_FOR: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct Dialogs {
    queue: VecDeque<PromptRequest>,
    toasts: Vec<(String, Instant)>,
    /// Text fields of the prompt at the front of the queue.
    fields: Vec<String>,
    remember: bool,
}

enum Answer {
    Ok,
    Cancel,
}

impl Dialogs {
    pub fn push(&mut self, r: PromptRequest) {
        self.queue.push_back(r);
    }

    pub fn toast(&mut self, msg: String) {
        self.toasts.push((msg, Instant::now()));
    }

    /// A prompt is waiting for the user.
    pub fn is_open(&self) -> bool {
        !self.queue.is_empty()
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        self.show_toasts(ctx);
        // Drop prompts whose connection has gone away (tab closed, network lost).
        while self.queue.front().is_some_and(reply_closed) {
            self.next();
        }
        let Some(front) = self.queue.front() else {
            return;
        };
        let n_fields = match front {
            PromptRequest::HostKeyUnknown { .. } => 0,
            PromptRequest::Password { .. } | PromptRequest::Passphrase { .. } => 1,
            PromptRequest::KeyboardInteractive { prompts, .. } => prompts.len(),
        };
        self.fields.resize(n_fields, String::new());

        let mut answer = None;
        let fields = &mut self.fields;
        let remember = &mut self.remember;
        egui::Modal::new(egui::Id::unique("prompt"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.set_width(420.0);
                answer = match front {
                    PromptRequest::HostKeyUnknown {
                        hop,
                        key_type,
                        fingerprint,
                        ..
                    } => host_key(ui, hop, key_type, fingerprint),
                    PromptRequest::Password { hop, .. } => secret(
                        ui,
                        "Passwort",
                        &format!("Passwort für {hop}"),
                        fields,
                        remember,
                    ),
                    PromptRequest::Passphrase { key_path, .. } => secret(
                        ui,
                        "Passphrase",
                        &format!("Passphrase für {}", key_path.display()),
                        fields,
                        remember,
                    ),
                    PromptRequest::KeyboardInteractive {
                        hop,
                        name,
                        instructions,
                        prompts,
                        ..
                    } => keyboard_interactive(ui, hop, name, instructions, prompts, fields),
                };
            });

        if let Some(a) = answer {
            let ok = matches!(a, Answer::Ok);
            let fields = std::mem::take(&mut self.fields);
            let remember = std::mem::take(&mut self.remember);
            let Some(req) = self.queue.pop_front() else {
                return;
            };
            match req {
                PromptRequest::HostKeyUnknown { reply, .. } => {
                    let _ = reply.send(ok);
                }
                PromptRequest::Password { reply, .. } | PromptRequest::Passphrase { reply, .. } => {
                    let _ = reply.send(ok.then(|| SecretAnswer {
                        value: fields.into_iter().next().unwrap_or_default(),
                        remember,
                    }));
                }
                PromptRequest::KeyboardInteractive { reply, .. } => {
                    let _ = reply.send(ok.then_some(fields));
                }
            }
        }
    }

    fn next(&mut self) {
        self.queue.pop_front();
        self.fields.clear();
        self.remember = false;
    }

    fn show_toasts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.toasts
            .retain(|(_, t)| now.duration_since(*t) < TOAST_FOR);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
            .interactable(false)
            .show(ctx, |ui| {
                for (msg, t) in &self.toasts {
                    let left = TOAST_FOR
                        .saturating_sub(now.duration_since(*t))
                        .as_secs_f32();
                    let alpha = left.clamp(0.0, 0.5) * 2.0;
                    Frame::new()
                        .fill(GRAPHIT.field.gamma_multiply(alpha))
                        .corner_radius(CornerRadius::same(10))
                        .stroke(Stroke::new(1.0, GRAPHIT.edge.gamma_multiply(alpha)))
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg).color(GRAPHIT.ink.gamma_multiply(alpha)));
                        });
                    ui.add_space(6.0);
                }
            });
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn reply_closed(r: &PromptRequest) -> bool {
    match r {
        PromptRequest::HostKeyUnknown { reply, .. } => reply.is_closed(),
        PromptRequest::Password { reply, .. } | PromptRequest::Passphrase { reply, .. } => {
            reply.is_closed()
        }
        PromptRequest::KeyboardInteractive { reply, .. } => reply.is_closed(),
    }
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(16.0)
            .family(egui::FontFamily::Name(theme::UI_FONT_BOLD.into()))
            .color(GRAPHIT.ink),
    );
    ui.add_space(10.0);
}

fn accent_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(ON_ACCENT)).fill(GRAPHIT.accent))
}

fn host_key(ui: &mut egui::Ui, hop: &str, key_type: &str, fingerprint: &str) -> Option<Answer> {
    title(ui, "Unbekannter Host");
    ui.label(
        RichText::new(format!(
            "Die Echtheit von {hop} kann nicht bestätigt werden. Vertraue dem Host nur, \
             wenn der Fingerabdruck mit dem des Servers übereinstimmt."
        ))
        .color(GRAPHIT.mute),
    );
    ui.add_space(10.0);
    ui.label(RichText::new(format!("{key_type}-Schlüssel")).color(GRAPHIT.ink));
    ui.label(
        RichText::new(fingerprint)
            .family(egui::FontFamily::Name(theme::MONO_FONT.into()))
            .color(GRAPHIT.accent),
    );
    ui.add_space(14.0);
    let mut a = None;
    ui.horizontal(|ui| {
        if accent_button(ui, "Vertrauen").clicked() {
            a = Some(Answer::Ok);
        }
        if ui.button("Abbrechen").clicked() {
            a = Some(Answer::Cancel);
        }
    });
    // Enter deliberately does not trust: that must be a click.
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        a = Some(Answer::Cancel);
    }
    a
}

/// Text fields for the prompt. Keeps keyboard focus inside the fields, so
/// toggling "Merken" does not steal it and Enter still submits.
fn fields_ui(ui: &mut egui::Ui, labels: &[(String, bool)], fields: &mut [String]) {
    let mut ids = Vec::new();
    for ((label, echo), value) in labels.iter().zip(fields.iter_mut()) {
        if !label.is_empty() {
            ui.label(RichText::new(label.trim()).color(GRAPHIT.mute));
        }
        let r = ui.add(
            egui::TextEdit::singleline(value)
                .password(!echo)
                .desired_width(f32::INFINITY),
        );
        ids.push(r.id);
        ui.add_space(6.0);
    }
    let focused = ui.memory(|m| m.focused());
    if let Some(first) = ids.first()
        && !focused.is_some_and(|f| ids.contains(&f))
    {
        ui.memory_mut(|m| m.request_focus(*first));
    }
}

fn ok_cancel(ui: &mut egui::Ui) -> Option<Answer> {
    let mut a = None;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if accent_button(ui, "OK").clicked() {
            a = Some(Answer::Ok);
        }
        if ui.button("Abbrechen").clicked() {
            a = Some(Answer::Cancel);
        }
    });
    ui.input(|i| {
        if i.key_pressed(egui::Key::Escape) {
            a = Some(Answer::Cancel);
        } else if i.key_pressed(egui::Key::Enter) {
            a = Some(Answer::Ok);
        }
    });
    a
}

fn secret(
    ui: &mut egui::Ui,
    heading: &str,
    label: &str,
    fields: &mut [String],
    remember: &mut bool,
) -> Option<Answer> {
    title(ui, heading);
    fields_ui(ui, &[(label.to_owned(), false)], fields);
    ui.checkbox(remember, "Merken")
        .on_hover_text("Im Schlüsselbund des Systems speichern");
    ok_cancel(ui)
}

fn keyboard_interactive(
    ui: &mut egui::Ui,
    hop: &str,
    name: &str,
    instructions: &str,
    prompts: &[(String, bool)],
    fields: &mut [String],
) -> Option<Answer> {
    title(
        ui,
        if name.trim().is_empty() {
            "Anmeldung"
        } else {
            name.trim()
        },
    );
    ui.label(RichText::new(hop).color(GRAPHIT.mute));
    if !instructions.trim().is_empty() {
        ui.label(RichText::new(instructions.trim()).color(GRAPHIT.ink));
    }
    ui.add_space(8.0);
    fields_ui(ui, prompts, fields);
    ok_cancel(ui)
}
