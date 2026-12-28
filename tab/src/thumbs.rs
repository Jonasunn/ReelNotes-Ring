//! A small picture from each recording, made in the background with the plugin's ffmpeg and kept
//! in the plugin's data folder. Only pictures that are about to be shown are made.

use reelnotes_plugin_api::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

pub const W: usize = 240;
pub const H: usize = 135;

pub struct Thumbs {
    /// None: on its way, or it couldn't be made.
    have: HashMap<String, Option<egui::TextureHandle>>,
    ask: Sender<(String, PathBuf)>,
    got: Receiver<(String, Vec<u8>)>,
}

fn file_name(id: &str) -> String {
    let name: String = id.rsplit('/').next().unwrap_or(id).chars().map(|c| if c.is_alphanumeric() || "-_. ".contains(c) { c } else { '_' }).collect();
    format!("{name}.rgb")
}

fn make(ffmpeg: &Path, video: &Path) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};
    // a second in: the first frames are often grey. Very short videos: the first frame.
    for at in ["1", "0"] {
        let mut c = Command::new(ffmpeg);
        c.args(["-v", "error", "-ss", at, "-i"]).arg(video);
        c.args(["-frames:v", "1", "-an", "-vf"]).arg(format!("scale={W}:{H}:force_original_aspect_ratio=increase,crop={W}:{H}"));
        c.args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        c.stdin(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000 | 0x0000_4000); // no window, below normal priority
        }
        let out = c.output().ok()?.stdout;
        if out.len() == W * H * 3 {
            return Some(out);
        }
    }
    None
}

impl Thumbs {
    pub fn start(ctx: &egui::Context, plugin_dir: &Path, data_dir: &Path) -> Thumbs {
        let ffmpeg = plugin_dir.join("app").join("node_modules").join("ffmpeg-for-homebridge").join("ffmpeg.exe");
        let dir = data_dir.join("thumbs");
        let (ask, asked) = channel::<(String, PathBuf)>();
        let (send, got) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&dir);
            let mut waiting: Vec<(String, PathBuf)> = Vec::new();
            loop {
                if waiting.is_empty() {
                    match asked.recv() {
                        Ok(a) => waiting.push(a),
                        Err(_) => return,
                    }
                }
                waiting.extend(asked.try_iter());
                // the newest wish first: that is what the user is looking at
                let Some((id, video)) = waiting.pop() else { continue };
                let file = dir.join(file_name(&id));
                let kept = std::fs::read(&file).ok().filter(|b| b.len() == W * H * 3);
                let picture = kept.or_else(|| {
                    let b = make(&ffmpeg, &video)?;
                    let _ = std::fs::write(&file, &b);
                    Some(b)
                });
                if let Some(b) = picture {
                    if send.send((id, b)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
        });
        Thumbs { have: HashMap::new(), ask, got }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((id, b)) = self.got.try_recv() {
            let t = ctx.load_texture(format!("ring-{id}"), egui::ColorImage::from_rgb([W, H], &b), egui::TextureOptions::LINEAR);
            self.have.insert(id, Some(t));
        }
    }

    pub fn get(&mut self, id: &str, video: &Path) -> Option<egui::TextureId> {
        if let Some(t) = self.have.get(id) {
            return t.as_ref().map(|t| t.id());
        }
        self.have.insert(id.to_string(), None);
        let _ = self.ask.send((id.to_string(), video.to_path_buf()));
        None
    }
}
