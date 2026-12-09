//! AUTO KEY tab: a list of keys, each held or tapped on its own interval, all started together.
use super::auto_tab::combo;
use super::theme::{self, bold, btn, caption, readout, Palette};
use super::{capture_status, card_header, status_height, key_cell, key_label, num_field, Act, Snap};
use crate::config::{ClickerConfig, KeyEntry};
use crate::core::CaptureTarget;
use crate::hotkey;
use crate::i18n::t;

/// (caption key, width) shared by the header and every row.
const COLUMNS: [(&str, f32); 4] = [("key_column", 170.0), ("mode", 120.0), ("interval_ms", 110.0), ("", 26.0)];
const LIST_HEIGHT: f32 = 304.0;

pub fn show(ui: &mut egui::Ui, cfg: &mut ClickerConfig, snap: &Snap, p: &Palette, acts: &mut Vec<Act>) {
    let w = ui.available_width();
    let k = &mut cfg.auto_key;

    theme::card(p).show(ui, |ui| {
        ui.set_width(w - 22.0);
        card_header(ui, p, t("autokey_title"), |ui| {
            // Editing the list while it runs would not reach the running worker; small() keeps the header height
            if ui.add_enabled(!snap.autokey_running, egui::Button::new(btn(&format!("+ {}", t("add_key")))).small()).clicked() {
                k.keys.push(KeyEntry { key: String::new(), ..Default::default() });
            }
            ui.label(readout(format!("{}: {}", t("presses"), snap.autokey_count)));
        });

        let [c0, c1, c2, c3] = COLUMNS.map(|c| c.1);
        let row_margin = egui::Margin { left: 6, right: 4, top: 2, bottom: 2 };
        let list_h = LIST_HEIGHT - status_height(ui, snap, |c| matches!(c, CaptureTarget::AutoKeyKey(_)));
        let mut remove = None;
        egui::Frame::new().fill(p.base).corner_radius(theme::RADIUS_CONTROL).inner_margin(4).show(ui, |ui| {
            egui::Frame::new().inner_margin(row_margin).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (text, width) in COLUMNS {
                        theme::cell(ui, width, egui::Align::Min, |ui| ui.label(caption(p, t(text))));
                    }
                });
            });
            egui::ScrollArea::vertical().max_height(list_h).min_scrolled_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if k.keys.is_empty() {
                    ui.add_space(list_h / 2.0 - 12.0);
                    ui.vertical_centered(|ui| ui.label(egui::RichText::new(t("no_keys")).color(p.dim)));
                }
                for (i, entry) in k.keys.iter_mut().enumerate() {
                    let fill = if i % 2 == 0 { p.panel } else { egui::Color32::TRANSPARENT };
                    egui::Frame::new().fill(fill).corner_radius(theme::RADIUS_CONTROL).inner_margin(row_margin).show(ui, |ui| {
                        ui.add_enabled_ui(!snap.autokey_running, |ui| {
                            ui.horizontal(|ui| {
                                let left = egui::Align::Min;
                                theme::cell(ui, c0, left, |ui| key_cell(ui, p, snap, &entry.key, CaptureTarget::AutoKeyKey(i), c0 - 8.0, acts));
                                let mut mode = if entry.hold { "hold_key" } else { "tap" }.to_string();
                                theme::cell(ui, c1, left, |ui| combo(ui, &format!("key_mode{i}"), &mut mode, &["tap", "hold_key"], c1 - 12.0));
                                entry.hold = mode == "hold_key";
                                theme::cell(ui, c2, left, |ui| num_field(ui, ("key_interval", i), &mut entry.interval_ms, c2 - 10.0, !entry.hold, false, 100));
                                let del = egui::Button::new(bold("×", 15.0).color(theme::ALERT)).fill(egui::Color32::TRANSPARENT).stroke(egui::Stroke::NONE).min_size(egui::vec2(c3, 24.0));
                                // Deleting during a key capture would shift the entry the key is meant for
                                if ui.add_enabled(snap.capture.is_none(), del).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    remove = Some(i);
                                }
                            });
                        });
                    });
                }
            });
        });
        if let Some(i) = remove {
            k.keys.remove(i);
        }
        capture_status(ui, snap, |c| matches!(c, CaptureTarget::AutoKeyKey(_)));
    });

    let hk = key_label(&k.hotkey);
    let (text, fill, hover, color) = if snap.autokey_running {
        (format!("■  {} ({hk})", t("stop_autokey").to_uppercase()), theme::ALERT, theme::ALERT_HOVER, egui::Color32::WHITE)
    } else {
        (format!("▶  {} ({hk})", t("start_autokey").to_uppercase()), theme::AMBER, theme::AMBER_HOVER, p.base)
    };
    let enabled = snap.autokey_running || k.keys.iter().any(|e| hotkey::is_valid(&e.key));
    let resp = ui.add_enabled_ui(enabled, |ui| theme::action_button(ui, bold(text, 14.0).color(color), fill, hover, egui::vec2(w, 44.0))).inner;
    if resp.clicked() {
        acts.push(Act::ToggleAutoKey);
    }
}
