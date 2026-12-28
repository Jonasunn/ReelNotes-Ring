//! Puts a recording at the end of the timeline in ReelNotes' Edit tab.
//!
//! The plugin API has no call for this, so it goes the way a user would: Ctrl+2 opens the Edit
//! tab, and a file dropped there from Explorer lands on the timeline. ReelNotes calls the
//! plugin's `tick` before it reads keys and dropped files, so both are handed over there, one
//! frame apart (a file dropped while a plugin's tab is open is the plugin's own).

use reelnotes_plugin_api::egui;
use std::path::PathBuf;

const TRIES: u32 = 5;

#[derive(Default)]
enum Step {
    #[default]
    Idle,
    Open(PathBuf, u32),
    Opened(PathBuf, u32),
}

#[derive(Default)]
pub struct ToTimeline {
    step: Step,
    /// The Ring tab has been drawn since the last tick: the Edit tab isn't open yet.
    drawn: bool,
}

impl ToTimeline {
    pub fn send(&mut self, ctx: &egui::Context, path: PathBuf) {
        // ReelNotes ignores its keys while a text field has the focus
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        self.step = Step::Open(path, 0);
        ctx.request_repaint();
    }

    pub fn tab_drawn(&mut self) {
        self.drawn = true;
    }

    /// False: the Edit tab couldn't be opened.
    pub fn tick(&mut self, ctx: &egui::Context) -> bool {
        let drawn = std::mem::take(&mut self.drawn);
        let (path, tries) = match std::mem::take(&mut self.step) {
            Step::Idle => return true,
            Step::Opened(path, _) if !drawn => {
                ctx.input_mut(|i| i.raw.dropped_files.push(egui::DroppedFile { path: Some(path), ..Default::default() }));
                ctx.request_repaint();
                return true;
            }
            Step::Open(p, n) | Step::Opened(p, n) => (p, n),
        };
        if tries >= TRIES {
            return false;
        }
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Key {
                key: egui::Key::Num2,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers { ctrl: true, command: true, ..Default::default() },
            })
        });
        self.step = Step::Opened(path, tries + 1);
        ctx.request_repaint();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of a stand-in for ReelNotes: tick, then keys and files, then the open tab.
    fn frame(ctx: &egui::Context, t: &mut ToTimeline, edit: &mut bool, got: &mut Vec<PathBuf>, deaf: bool) -> bool {
        let mut ok = true;
        let _ = ctx.run(Default::default(), |ctx| {
            ok = t.tick(ctx);
            if *edit {
                got.extend(ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>()));
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num2)) && !deaf {
                *edit = true;
            }
            if !*edit {
                t.tab_drawn();
            }
        });
        ok
    }

    #[test]
    fn opens_the_edit_tab_and_drops_the_file_once() {
        let (ctx, mut t, mut edit, mut got) = (egui::Context::default(), ToTimeline::default(), false, Vec::new());
        assert!(frame(&ctx, &mut t, &mut edit, &mut got, false));
        assert!(!edit, "nothing happens unasked");
        t.send(&ctx, PathBuf::from("a.mp4"));
        for _ in 0..6 {
            assert!(frame(&ctx, &mut t, &mut edit, &mut got, false));
        }
        assert!(edit);
        assert_eq!(got, [PathBuf::from("a.mp4")]);
    }

    #[test]
    fn gives_up_when_the_edit_tab_does_not_open() {
        let (ctx, mut t, mut edit, mut got) = (egui::Context::default(), ToTimeline::default(), false, Vec::new());
        t.tab_drawn();
        t.send(&ctx, PathBuf::from("a.mp4"));
        let failed = (0..12).filter(|_| !frame(&ctx, &mut t, &mut edit, &mut got, true)).count();
        assert_eq!((failed, got.len()), (1, 0));
    }
}
