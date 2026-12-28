//! The recordings: a player on top (ReelNotes' own, Host::video_frame), its controls, and a strip
//! of pictures below. Arrow keys or the mouse move between recordings.

use crate::thumbs::Thumbs;
use crate::{kind, when, DIM, GREEN, RED};
use reelnotes_plugin_api::egui::{self, vec2, Align2, Color32, FontId, Key, Modifiers, Rect, Sense, Stroke, StrokeKind};
use reelnotes_plugin_api::Host;
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const BLUE: Color32 = Color32::from_rgb(0x3D, 0xA7, 0xEB);
const CARD: egui::Vec2 = vec2(168.0, 94.5);
const GAP: f32 = 8.0;
const LABEL_H: f32 = 22.0;
/// The player opens a video when the selection has rested this long (holding an arrow key down
/// runs through the pictures without opening every video).
const REST: Duration = Duration::from_millis(180);

pub struct Viewer {
    selected: Option<String>,
    index: usize,
    changed_at: Instant,
    scroll_to: bool,
    time: f64,
    length: Option<f64>,
    playing: bool,
    /// When `time` was last moved on (None: the video hasn't been shown yet).
    clock: Option<Instant>,
    /// This recording can't be played: it isn't tried again in every frame.
    broken: bool,
}

pub fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Where the selection is in the list now: by name, or the same place if it is gone.
fn locate(ids: &[&str], selected: Option<&str>, index: usize) -> Option<usize> {
    let last = ids.len().checked_sub(1)?;
    Some(selected.and_then(|s| ids.iter().position(|i| *i == s)).unwrap_or(index.min(last)))
}

fn path_of(r: &Value) -> PathBuf {
    PathBuf::from(r["path"].as_str().unwrap_or(""))
}

fn id_of(r: &Value) -> &str {
    r["id"].as_str().unwrap_or("")
}

fn kind_colour(k: &Value) -> Color32 {
    match k.as_str() {
        Some("ding") => GREEN,
        Some("motion") => BLUE,
        _ => RED,
    }
}

impl Viewer {
    pub fn new() -> Viewer {
        Viewer { selected: None, index: 0, changed_at: Instant::now(), scroll_to: false, time: 0.0, length: None, playing: false, clock: None, broken: false }
    }

    fn select(&mut self, list: &[Value], i: usize, play: bool) {
        let id = id_of(&list[i]);
        self.index = i;
        if self.selected.as_deref() == Some(id) {
            return;
        }
        self.selected = Some(id.to_string());
        self.changed_at = Instant::now();
        self.scroll_to = true;
        self.time = 0.0;
        self.length = None;
        self.playing = play;
        self.clock = None;
        self.broken = false;
    }

    fn toggle(&mut self) {
        if self.broken {
            return;
        }
        // at the end: from the start again
        if !self.playing && self.length.is_some_and(|l| self.time >= l - 0.1) {
            self.time = 0.0;
        }
        self.playing = !self.playing;
        self.clock = None;
    }

    /// Returns the recording to put on the timeline, if asked for.
    pub fn ui(&mut self, ui: &mut egui::Ui, en: bool, list: &[Value], thumbs: &mut Thumbs, host: &mut dyn Host) -> Option<PathBuf> {
        let t = |is: &'static str, e: &'static str| if en { e } else { is };
        thumbs.poll(ui.ctx());
        let ids: Vec<&str> = list.iter().map(id_of).collect();
        let Some(i) = locate(&ids, self.selected.as_deref(), self.index) else {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| ui.colored_label(DIM, t("Engar upptökur enn.", "No recordings yet.")));
            return None;
        };
        self.select(list, i, false);

        let mut go: Option<usize> = None;
        if !ui.ctx().wants_keyboard_input() {
            let hit = |k: Key| ui.input_mut(|inp| inp.consume_key(Modifiers::NONE, k));
            if hit(Key::ArrowRight) || hit(Key::ArrowDown) {
                go = Some(i + 1);
            }
            if hit(Key::ArrowLeft) || hit(Key::ArrowUp) {
                go = i.checked_sub(1);
            }
            if hit(Key::Home) {
                go = Some(0);
            }
            if hit(Key::End) {
                go = Some(list.len() - 1);
            }
            if hit(Key::Space) {
                self.toggle();
            }
        }

        let rec = &list[i];
        let path = path_of(rec);
        let mut to_timeline = None;
        let strip_h = CARD.y + LABEL_H + 16.0;
        let width = ui.available_width();
        let height = (ui.available_height() - strip_h - 84.0).max(160.0);
        let (frame, video) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        self.picture(ui, frame, &path, rec, thumbs, host, en);

        // arrows on the picture's edges
        for (left, target) in [(true, i.checked_sub(1)), (false, Some(i + 1).filter(|n| *n < list.len()))] {
            let Some(n) = target else { continue };
            let x = if left { frame.left() + 34.0 } else { frame.right() - 34.0 };
            let r = Rect::from_center_size(egui::pos2(x, frame.center().y), vec2(44.0, 64.0));
            let resp = ui.interact(r, ui.id().with(("ring-arrow", left)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let c = r.center();
            ui.painter().rect_filled(r, 8.0, Color32::from_black_alpha(if resp.hovered() { 190 } else { 110 }));
            let d = if left { 6.0 } else { -6.0 };
            let line = Stroke::new(3.0_f32, Color32::from_white_alpha(if resp.hovered() { 255 } else { 180 }));
            ui.painter().line_segment([c + vec2(d, -12.0), c - vec2(d, 0.0)], line);
            ui.painter().line_segment([c - vec2(d, 0.0), c + vec2(d, 12.0)], line);
            if resp.clicked() {
                go = Some(n);
            }
        }
        if video.clicked() {
            self.toggle();
        }

        self.scrubber(ui, width);
        ui.horizontal(|ui| {
            let label = if self.playing { t("⏸ Stöðva", "⏸ Pause") } else { t("▶ Spila", "▶ Play") };
            if ui.add_sized([92.0, 28.0], egui::Button::new(label)).on_hover_text(t("Bilslá", "Space")).clicked() {
                self.toggle();
            }
            ui.colored_label(DIM, format!("{} / {}", clock(self.time), self.length.map_or("–:––".into(), clock)));
            ui.add_space(6.0);
            ui.colored_label(kind_colour(&rec["kind"]), egui::RichText::new(kind(en, &rec["kind"])).strong());
            ui.strong(when(id_of(rec)));
            ui.colored_label(DIM, rec["camera"].as_str().unwrap_or(""));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = egui::Button::new(egui::RichText::new(t("Setja á tímalínu", "Add to timeline")).color(Color32::WHITE).strong()).fill(Color32::from_rgb(0x1F, 0x6F, 0xB2)).min_size(vec2(0.0, 28.0));
                if ui.add(b).on_hover_text(t("Bætir upptökunni aftast á tímalínuna í Klippa", "Puts the recording at the end of the timeline in Edit")).clicked() {
                    to_timeline = Some(path.clone());
                }
                if ui.add(egui::Button::new(t("Opna í Rýna", "Open in Review")).min_size(vec2(0.0, 28.0))).clicked() {
                    host.open_in_review(&path);
                }
                if ui.add(egui::Button::new(t("Sýna í safni", "Show in library")).min_size(vec2(0.0, 28.0))).clicked() {
                    host.show_in_library(&path);
                }
            });
        });
        ui.add_space(4.0);

        let scroll_to = std::mem::take(&mut self.scroll_to);
        self.strip(ui, en, list, i, scroll_to, thumbs, &mut go, &mut to_timeline);
        if let Some(n) = go.filter(|n| *n < list.len()) {
            self.select(list, n, true);
            ui.ctx().request_repaint();
        }
        if to_timeline.is_some() {
            self.playing = false;
        }
        to_timeline
    }

    #[allow(clippy::too_many_arguments)]
    fn picture(&mut self, ui: &mut egui::Ui, frame: Rect, path: &std::path::Path, rec: &Value, thumbs: &mut Thumbs, host: &mut dyn Host, en: bool) {
        ui.painter().rect_filled(frame, 0.0, Color32::BLACK);
        if self.broken {
            let text = if en { "This recording can't be played." } else { "Ekki er hægt að spila þessa upptöku." };
            ui.painter().text(frame.center(), Align2::CENTER_CENTER, text, FontId::proportional(14.0), RED);
            return;
        }
        let rested = self.changed_at.elapsed();
        if rested < REST {
            if let Some(tex) = thumbs.get(id_of(rec), path) {
                let w = frame.width().min(frame.height() * 16.0 / 9.0);
                let r = Rect::from_center_size(frame.center(), vec2(w, w * 9.0 / 16.0));
                ui.painter().image(tex, r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            ui.ctx().request_repaint_after(REST - rested);
            return;
        }
        if self.playing {
            if let Some(c) = self.clock {
                self.time += c.elapsed().as_secs_f64();
            }
            if let Some(l) = self.length.filter(|l| self.time >= *l) {
                self.time = l;
                self.playing = false;
            }
            self.clock = Some(Instant::now());
        }
        let first = self.length.is_none();
        self.length = host.video_frame(ui, "ring", path, frame, self.time, self.playing);
        self.broken = self.length.is_none();
        if first && self.playing {
            // opening the file took a moment: that is not part of the playing time
            self.clock = Some(Instant::now());
        }
        if self.playing {
            ui.ctx().request_repaint();
        }
    }

    fn scrubber(&mut self, ui: &mut egui::Ui, width: f32) {
        let (r, resp) = ui.allocate_exact_size(vec2(width, 18.0), Sense::click_and_drag());
        let length = self.length.unwrap_or(0.0);
        if let Some(p) = resp.interact_pointer_pos().filter(|_| length > 0.0) {
            self.time = ((p.x - r.left()) / r.width()).clamp(0.0, 1.0) as f64 * length;
            self.clock = None;
        }
        let part = if length > 0.0 { (self.time / length).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let x = r.left() + r.width() * part;
        let bar = Rect::from_min_max(egui::pos2(r.left(), r.center().y - 2.0), egui::pos2(r.right(), r.center().y + 2.0));
        ui.painter().rect_filled(bar, 2.0, Color32::from_gray(60));
        ui.painter().rect_filled(Rect::from_min_max(bar.min, egui::pos2(x, bar.max.y)), 2.0, BLUE);
        ui.painter().circle_filled(egui::pos2(x.clamp(r.left() + 6.0, r.right() - 6.0), r.center().y), if resp.hovered() || resp.dragged() { 7.0 } else { 5.0 }, Color32::WHITE);
    }

    #[allow(clippy::too_many_arguments)]
    fn strip(&mut self, ui: &mut egui::Ui, en: bool, list: &[Value], current: usize, scroll_to: bool, thumbs: &mut Thumbs, go: &mut Option<usize>, to_timeline: &mut Option<PathBuf>) {
        let step = CARD.x + GAP;
        // the mouse wheel moves the strip sideways
        ui.style_mut().always_scroll_the_only_direction = true;
        egui::ScrollArea::horizontal().id_salt("ring-strip").auto_shrink([false, true]).show_viewport(ui, |ui, view| {
            let (all, _) = ui.allocate_exact_size(vec2(step * list.len() as f32 - GAP, CARD.y + LABEL_H), Sense::hover());
            let card = |n: usize| Rect::from_min_size(all.min + vec2(step * n as f32, 0.0), CARD);
            if scroll_to {
                ui.scroll_to_rect(card(current).expand2(vec2(step, 0.0)), None);
            }
            let from = (view.left() / step).floor().max(0.0) as usize;
            let to = ((view.right() / step).ceil().max(0.0) as usize).min(list.len());
            for n in from..to {
                let rec = &list[n];
                let r = card(n);
                let whole = Rect::from_min_max(r.min, r.max + vec2(0.0, LABEL_H));
                let resp = ui.interact(whole, ui.id().with(("ring-card", n)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(r, 4.0, Color32::from_gray(32));
                if let Some(tex) = thumbs.get(id_of(rec), &path_of(rec)) {
                    ui.painter().image(tex, r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                }
                if n == current {
                    ui.painter().rect_stroke(r, 4.0, Stroke::new(3.0_f32, BLUE), StrokeKind::Inside);
                } else if resp.contains_pointer() {
                    ui.painter().rect_stroke(r, 4.0, Stroke::new(1.5_f32, Color32::from_gray(200)), StrokeKind::Inside);
                }
                let y = r.bottom() + LABEL_H / 2.0;
                ui.painter().circle_filled(egui::pos2(r.left() + 6.0, y), 4.0, kind_colour(&rec["kind"]));
                let colour = if n == current { Color32::WHITE } else { Color32::from_gray(180) };
                ui.painter().text(egui::pos2(r.left() + 15.0, y), Align2::LEFT_CENTER, format!("{} · {}", when(id_of(rec)), kind(en, &rec["kind"])), FontId::proportional(11.0), colour);
                let mut added = false;
                if resp.contains_pointer() {
                    let b = Rect::from_min_size(r.right_top() + vec2(-32.0, 6.0), vec2(26.0, 26.0));
                    let plus = ui.interact(b, ui.id().with(("ring-add", n)), Sense::click()).on_hover_text(if en { "Add to timeline" } else { "Setja á tímalínu" });
                    ui.painter().rect_filled(b, 5.0, if plus.hovered() { BLUE } else { Color32::from_black_alpha(190) });
                    let (c, line) = (b.center(), Stroke::new(2.0_f32, Color32::WHITE));
                    ui.painter().line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], line);
                    ui.painter().line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], line);
                    if plus.clicked() {
                        added = true;
                        *to_timeline = Some(path_of(rec));
                    }
                }
                if resp.clicked() && !added {
                    *go = Some(n);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_follows_its_recording() {
        assert_eq!(locate(&[], None, 0), None);
        assert_eq!(locate(&["b", "a"], None, 0), Some(0));
        assert_eq!(locate(&["new", "b", "a"], Some("b"), 0), Some(1), "a new recording came in front");
        assert_eq!(locate(&["b"], Some("a"), 1), Some(0), "the last one was deleted");
    }

    #[test]
    fn clock_text() {
        assert_eq!((clock(0.0), clock(65.9), clock(-1.0)), ("0:00".into(), "1:05".into(), "0:00".into()));
    }
}
