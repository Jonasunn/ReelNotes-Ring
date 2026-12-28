//! The Ring tab in ReelNotes. The recording itself is done by the program in app/, which keeps
//! going when ReelNotes is closed; this draws its state and passes commands on (link.rs).

mod link;
mod thumbs;
mod timeline;
mod viewer;

use link::Link;
use reelnotes_plugin_api::{egui, Host, Plugin};
use serde_json::{json, Value};

const RED: egui::Color32 = egui::Color32::from_rgb(0xFF, 0x7A, 0x73);
const GREEN: egui::Color32 = egui::Color32::from_rgb(0x4C, 0xAF, 0x50);
const DIM: egui::Color32 = egui::Color32::from_rgb(0x9A, 0x9B, 0xA0);

/// The settings being edited.
#[derive(Clone, PartialEq)]
struct Form {
    folder: String,
    on_ding: bool,
    on_motion: bool,
    seconds: u32,
    motion_pause: u32,
    keep_days: u32,
}

impl Form {
    fn read(v: &Value) -> Form {
        let n = |k: &str| v[k].as_u64().unwrap_or(0) as u32;
        Form {
            folder: v["folder"].as_str().unwrap_or("").into(),
            on_ding: v["onDing"] == true,
            on_motion: v["onMotion"] == true,
            seconds: n("seconds"),
            motion_pause: n("motionPause"),
            keep_days: n("keepDays"),
        }
    }
    fn json(&self) -> Value {
        json!({"folder": self.folder, "onDing": self.on_ding, "onMotion": self.on_motion, "seconds": self.seconds, "motionPause": self.motion_pause, "keepDays": self.keep_days})
    }
}

struct RingTab {
    link: Link,
    email: String,
    password: String,
    code: String,
    form: Option<Form>,
    /// The last event the user has been told about.
    told: Option<u64>,
    /// The page the user chose (None: the recordings, or signing in when that is needed).
    settings_page: Option<bool>,
    viewer: viewer::Viewer,
    thumbs: thumbs::Thumbs,
    timeline: timeline::ToTimeline,
}

/// "2026-12-28_13-41-05_ding_…" → "28.12.2026 13:41"
fn when(id: &str) -> String {
    let f = id.rsplit('/').next().unwrap_or(id);
    match (f.get(0..4), f.get(5..7), f.get(8..10), f.get(11..13), f.get(14..16)) {
        (Some(y), Some(m), Some(d), Some(h), Some(min)) => format!("{d}.{m}.{y} {h}:{min}"),
        _ => f.to_string(),
    }
}

fn kind(en: bool, k: &Value) -> &'static str {
    match (k.as_str().unwrap_or(""), en) {
        ("ding", false) => "Hringing",
        ("ding", true) => "Ring",
        ("motion", false) => "Hreyfing",
        ("motion", true) => "Motion",
        (_, false) => "Upptaka",
        (_, true) => "Recording",
    }
}

fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style()).inner_margin(14.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(title).size(16.0).strong());
        ui.add_space(6.0);
        add(ui);
    });
    ui.add_space(10.0);
}

impl RingTab {
    fn sign_in(&mut self, ui: &mut egui::Ui, en: bool, st: &Value, busy: bool) {
        let t = |is: &'static str, e: &'static str| if en { e } else { is };
        let msg = st["message"].as_str().unwrap_or("");
        section(ui, t("Skrá inn í Ring", "Sign in to Ring"), |ui| {
            if st["state"] == "code" {
                ui.label(t("Sláðu inn kóðann sem Ring sendi þér.", "Enter the code Ring sent you."));
                let r = ui.add(egui::TextEdit::singleline(&mut self.code).desired_width(160.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let ok = ui.add_enabled(!busy && !self.code.trim().is_empty(), egui::Button::new(t("Staðfesta", "Confirm"))).clicked();
                    if (ok || enter) && !busy && !self.code.trim().is_empty() {
                        self.link.send("code", json!({"code": std::mem::take(&mut self.code)}));
                    }
                    if ui.add_enabled(!busy, egui::Button::new(t("Byrja aftur", "Start over"))).clicked() {
                        self.link.send("logout", json!({}));
                    }
                });
            } else {
                ui.label(t(
                    "Lykilorðið er sent til Ring og er hvergi vistað. Aðeins aðgangslykill frá Ring er geymdur, dulkóðaður á þessari tölvu.",
                    "The password is sent to Ring and is not saved. Only an access key from Ring is kept, encrypted on this computer.",
                ));
                ui.add_space(6.0);
                ui.label(t("Netfang", "Email"));
                ui.add(egui::TextEdit::singleline(&mut self.email).desired_width(300.0));
                ui.label(t("Lykilorð", "Password"));
                let r = ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(300.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_space(6.0);
                let ready = !busy && !self.email.trim().is_empty() && !self.password.is_empty();
                if (ui.add_enabled(ready, egui::Button::new(t("Skrá inn", "Sign in"))).clicked() || enter) && ready {
                    self.link.send("login", json!({"email": self.email.trim(), "password": std::mem::take(&mut self.password)}));
                }
            }
            let error = match msg {
                "login-failed" => t("Innskráning tókst ekki. Athugaðu netfang og lykilorð.", "Couldn't sign in. Check the email and password."),
                "code-failed" => t("Kóðinn var ekki samþykktur. Reyndu aftur.", "The code was not accepted. Try again."),
                "expired" => t("Innskráningin er útrunnin. Skráðu þig inn aftur.", "The sign-in has expired. Sign in again."),
                _ => "",
            };
            if busy {
                ui.spinner();
            } else if !error.is_empty() {
                ui.colored_label(RED, error);
            }
        });
    }

    fn cameras(&self, ui: &mut egui::Ui, en: bool, st: &Value) {
        let t = |is: &'static str, e: &'static str| if en { e } else { is };
        let none = Vec::new();
        let cams = st["cameras"].as_array().unwrap_or(&none);
        if cams.is_empty() && st["state"] == "connected" {
            ui.label(t("Engin myndavél fannst á reikningnum.", "No camera was found on the account."));
        }
        for c in cams {
            ui.horizontal(|ui| {
                let job = st["active"].as_array().and_then(|a| a.iter().find(|j| j["id"] == c["id"]));
                ui.strong(c["name"].as_str().unwrap_or("Ring"));
                let off = c["offline"] == true;
                ui.colored_label(if off { RED } else { GREEN }, if off { t("ótengd", "offline") } else { t("tengd", "online") });
                if let Some(b) = c["battery"].as_f64() {
                    ui.colored_label(DIM, format!("{} {b:.0}%", t("rafhlaða", "battery")));
                }
                if let Some(j) = job {
                    ui.colored_label(RED, format!("● {} ({})", t("tekur upp", "recording"), kind(en, &j["kind"])));
                    if ui.button(t("Stöðva", "Stop")).clicked() {
                        self.link.send("stop", json!({"id": c["id"]}));
                    }
                } else if ui.button(t("Taka upp", "Record")).clicked() {
                    self.link.send("record", json!({"id": c["id"]}));
                }
                if st["lastError"]["camera"] == c["name"] {
                    ui.colored_label(RED, t("Síðasta upptaka mistókst", "The last recording failed"));
                }
            });
        }
    }
    fn old(&self, ui: &mut egui::Ui, en: bool, st: &Value) {
        let t = |is: &'static str, e: &'static str| if en { e } else { is };
        section(ui, t("Eldri upptökur hjá Ring", "Older recordings at Ring"), |ui| {
            ui.label(t(
                "Sæktu þær áður en þú segir upp áskriftinni, því þá missirðu aðgang að þeim. Leitað er 180 daga aftur í tímann.",
                "Fetch them before you cancel the subscription, because you lose access to them then. Looks 180 days back.",
            ));
            let b = &st["backup"];
            let running = b["running"] == true;
            ui.add_space(4.0);
            if ui.add_enabled(st["state"] == "connected" && !running, egui::Button::new(t("Sækja eldri upptökur", "Fetch older recordings"))).clicked() {
                self.link.send("backup", json!({}));
            }
            if b.is_object() {
                let head = if running { t("Sæki…", "Fetching…") } else if b["error"] == true { t("Stöðvaðist.", "Stopped.") } else { t("Lokið.", "Done.") };
                ui.label(format!(
                    "{head} {} {}, {} {}, {} {}, {} {}.",
                    t("Fundust", "Found"), b["found"], t("sóttar", "saved"), b["saved"], t("þegar til", "already here"), b["skipped"], t("mistókust", "failed"), b["failed"]
                ));
            }
        });
    }

    fn settings(&mut self, ui: &mut egui::Ui, en: bool, st: &Value) {
        let t = |is: &'static str, e: &'static str| if en { e } else { is };
        let saved = Form::read(&st["settings"]);
        let form = self.form.get_or_insert_with(|| saved.clone());
        let link = &self.link;
        section(ui, t("Stillingar", "Settings"), |ui| {
            egui::Grid::new("ring-settings").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                ui.label(t("Mappa fyrir upptökur", "Folder for recordings"));
                ui.add(egui::TextEdit::singleline(&mut form.folder).desired_width(360.0));
                ui.end_row();
                ui.label(t("Lengd upptöku", "Recording length"));
                ui.add(egui::DragValue::new(&mut form.seconds).range(10..=300).suffix(" s"));
                ui.end_row();
                ui.label(t("Hlé milli hreyfinga", "Pause between motions"));
                ui.add(egui::DragValue::new(&mut form.motion_pause).range(0..=3600).suffix(" s"));
                ui.end_row();
                ui.label(t("Eyða eftir (dagar, 0 = aldrei)", "Delete after (days, 0 = never)"));
                ui.add(egui::DragValue::new(&mut form.keep_days).range(0..=3650));
                ui.end_row();
            });
            ui.checkbox(&mut form.on_ding, t("Taka upp þegar hringt er", "Record when someone rings"));
            ui.checkbox(&mut form.on_motion, t("Taka upp þegar hreyfing greinist", "Record when motion is detected"));
            ui.add_space(4.0);
            if ui.add_enabled(*form != saved, egui::Button::new(t("Vista stillingar", "Save settings"))).clicked() {
                link.send("settings", form.json());
            }
            ui.separator();
            let mut auto = st["autostart"] == true;
            if ui.checkbox(&mut auto, t("Ræsa upptökuna þegar ég skrái mig inn í Windows", "Start recording when I sign in to Windows")).changed() {
                link.send("autostart", json!({"on": auto}));
            }
            ui.colored_label(DIM, t("Upptakan heldur áfram þótt ReelNotes sé lokað. Tölvan þarf að vera vakandi.", "Recording continues when ReelNotes is closed. The computer must be awake."));
            ui.horizontal(|ui| {
                if ui.button(t("Slökkva á upptöku", "Turn recording off")).clicked() {
                    link.quit();
                }
                if matches!(st["state"].as_str(), Some("connected" | "connecting")) && ui.button(t("Skrá út úr Ring", "Sign out of Ring")).clicked() {
                    link.send("logout", json!({}));
                }
            });
        });
    }
}

impl Plugin for RingTab {
    fn ui(&mut self, ui: &mut egui::Ui, host: &mut dyn Host) {
        let en = host.english();
        let t = |is: &'static str, e: &'static str| if en { e } else { is };
        let (st, list, stopped, start_failed, command_failed, busy) = {
            let s = self.link.lock();
            (s.state.clone(), s.recordings.clone(), s.stopped, s.start_failed, s.command_failed, s.busy > 0)
        };
        self.timeline.tab_drawn();
        let state = st["state"].as_str().unwrap_or("");
        let settings_page = self.settings_page.unwrap_or(matches!(state, "signed-out" | "code"));
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Ring").size(22.0).strong());
                for (page, name) in [(false, t("Upptökur", "Recordings")), (true, t("Stillingar", "Settings"))] {
                    if ui.selectable_label(settings_page == page, name).clicked() {
                        self.settings_page = Some(page);
                    }
                }
                ui.add_space(8.0);
                let (colour, text) = match state {
                    "connected" => (GREEN, t("Tengt við Ring", "Connected to Ring")),
                    "connecting" if st["message"] == "retrying" => (RED, t("Næ ekki sambandi við Ring, reyni aftur…", "Can't reach Ring, trying again…")),
                    "connecting" => (DIM, t("Tengist Ring…", "Connecting to Ring…")),
                    "signed-out" | "code" => (DIM, t("Ekki innskráð", "Not signed in")),
                    _ if stopped => (RED, t("Slökkt er á upptöku", "Recording is off")),
                    _ if start_failed => (RED, t("Upptökuforritið fór ekki í gang", "The recorder didn't start")),
                    _ => (DIM, t("Ræsi…", "Starting…")),
                };
                ui.colored_label(colour, text);
                if command_failed && !stopped {
                    ui.colored_label(RED, t("Þetta tókst ekki.", "That didn't work."));
                }
                if st.is_null() && stopped && ui.button(t("Kveikja á upptöku", "Turn recording on")).clicked() {
                    self.link.resume();
                }
            });
            if st.is_null() {
                self.form = None;
            }
            if !settings_page {
                self.cameras(ui, en, &st);
                ui.add_space(6.0);
                if let Some(path) = self.viewer.ui(ui, en, &list, &mut self.thumbs, host) {
                    if path.is_file() {
                        self.timeline.send(ui.ctx(), path);
                    } else {
                        host.toast(t("Upptakan er ekki lengur til", "The recording no longer exists"), true);
                    }
                }
                return;
            }
            ui.add_space(8.0);
            if st.is_null() {
                return;
            }
            egui::ScrollArea::vertical().id_salt("ring-tab").auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(820.0);
                match state {
                    "signed-out" | "code" => self.sign_in(ui, en, &st, busy),
                    "connected" | "connecting" => self.old(ui, en, &st),
                    _ => {}
                }
                self.settings(ui, en, &st);
            });
        });
    }
    /// Tells about new recordings, also while another tab is open.
    fn tick(&mut self, ctx: &egui::Context, host: &mut dyn Host) {
        if !self.timeline.tick(ctx) {
            host.toast(if host.english() { "Couldn't open the Edit tab" } else { "Gat ekki opnað Klippa" }, true);
        }
        let events: Vec<Value> = {
            let s = self.link.lock();
            let Some(e) = s.state["events"].as_array() else { return };
            e.clone()
        };
        let newest = events.last().and_then(|e| e["n"].as_u64()).unwrap_or(0);
        // older news is not told when the tab opens; a restarted recorder counts from the start
        let told = *self.told.get_or_insert(newest);
        for e in events.iter().filter(|e| e["n"].as_u64().unwrap_or(0) > told) {
            let camera = e["camera"].as_str().unwrap_or("Ring");
            let ok = e["ok"] == true;
            let text = match (ok, host.english()) {
                (true, false) => format!("Ring: ný upptaka frá {camera}"),
                (true, true) => format!("Ring: new recording from {camera}"),
                (false, false) => format!("Ring: upptaka frá {camera} mistókst"),
                (false, true) => format!("Ring: recording from {camera} failed"),
            };
            host.toast(&text, !ok);
        }
        self.told = Some(newest);
    }
}

fn create(ctx: &egui::Context, host: &mut dyn Host) -> Box<dyn Plugin> {
    // first of all: one table of waiting threads (docs/PLUGINS.md)
    unsafe { parking_lot_core::set_host(host.parking_lot() as *const parking_lot_core::HostParkingLot) };
    Box::new(RingTab {
        link: Link::start(ctx, host.plugin_dir(), host.data_dir()),
        email: String::new(),
        password: String::new(),
        code: String::new(),
        form: None,
        told: None,
        settings_page: None,
        viewer: viewer::Viewer::new(),
        thumbs: thumbs::Thumbs::start(ctx, &host.plugin_dir(), &host.data_dir()),
        timeline: Default::default(),
    })
}
reelnotes_plugin_api::export_plugin!(create);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_from_a_recording_id() {
        assert_eq!(when("2026-12-28/2026-12-28_13-41-05_ding_Front Door.mp4"), "28.12.2026 13:41");
        assert_eq!(when("þæö"), "þæö");
    }

    #[test]
    fn the_form_round_trips() {
        let v = json!({"folder": "C:\\R", "onDing": true, "onMotion": false, "seconds": 45, "motionPause": 120, "keepDays": 0});
        assert_eq!(Form::read(&v).json(), v);
    }

    #[test]
    fn parking_lot_layouts_match() {
        assert_eq!(std::mem::size_of::<parking_lot_core::HostParkingLot>(), std::mem::size_of::<reelnotes_plugin_api::HostParkingLot>());
    }
}
