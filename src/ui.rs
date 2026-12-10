use crate::audio::{compute_peaks, decode_waveform, Player};
use crate::engine;
use crate::i18n::Lang;
use crate::presets::{presets, Preset, Tier};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Input,
    Output,
    Info,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Normal,
    Ok,
    Err,
    Busy,
}

pub struct App {
    lang: Lang,
    presets: Vec<Preset>,
    preset_idx: usize,
    noise: f32,
    highpass: f32,
    voice: f32,
    normalize: bool,
    loudnorm: f64,
    eq: [f64; 5],
    file_path: Option<PathBuf>,
    file_name: String,
    file_size: u64,
    input_peaks: Vec<f32>,
    input_duration: f64,
    output_path: Option<PathBuf>,
    output_peaks: Vec<f32>,
    output_duration: f64,
    output_filename: String,
    active_tab: Tab,
    player: Player,
    volume: f32,
    loop_enabled: bool,
    range_sel: Option<(f64, f64)>,
    range_anchor: Option<f64>,
    dragging_eq: Option<usize>,
    seeking: bool,
    busy: bool,
    job_rx: Option<Receiver<Result<engine::EnhanceOut, String>>>,
    status: String,
    status_kind: StatusKind,
    save_dir: Option<PathBuf>,
}

const C_BG: (u8, u8, u8) = (20, 22, 24);
const C_PANEL: (u8, u8, u8) = (29, 33, 36);
const C_PANEL2: (u8, u8, u8) = (35, 40, 43);
const C_PLUGIN_TOP: (u8, u8, u8) = (42, 47, 51);
const C_PLUGIN_BOT: (u8, u8, u8) = (31, 36, 39);
const C_LINE: (u8, u8, u8) = (58, 65, 69);
const C_LINE2: (u8, u8, u8) = (47, 54, 57);
const C_TEXT: (u8, u8, u8) = (215, 221, 225);
const C_MUTED: (u8, u8, u8) = (138, 148, 155);
const C_DIM: (u8, u8, u8) = (102, 112, 117);
const C_ACCENT: (u8, u8, u8) = (216, 196, 106);
const C_GREEN: (u8, u8, u8) = (127, 211, 166);
const C_GREEN_DARK: (u8, u8, u8) = (94, 165, 122);
const C_ORANGE: (u8, u8, u8) = (240, 163, 90);
const C_PURPLE: (u8, u8, u8) = (191, 90, 242);

fn col(c: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

fn tier_color(tier: Tier) -> Color32 {
    match tier {
        Tier::Light => Color32::from_rgb(127, 211, 166),
        Tier::Medium => Color32::from_rgb(216, 196, 106),
        Tier::Orange => Color32::from_rgb(240, 163, 90),
        Tier::Full => Color32::from_rgb(191, 90, 242),
    }
}

fn config_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("DialogueClean");
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        return PathBuf::from(home).join(".config").join("dialogue-clean");
    }
    std::env::temp_dir().join("dialogue-clean-config")
}

fn load_setting(name: &str) -> Option<String> {
    let p = config_dir().join(name);
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn save_setting(name: &str, value: &str) {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(name), value);
}

fn fmt_time(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "0:00".to_string();
    }
    let m = (sec / 60.0).floor() as i64;
    let s = (sec % 60.0).floor() as i64;
    format!("{}:{:02}", m, s)
}

fn fmt_mmss_tenth(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "0:00.0".to_string();
    }
    let m = (sec / 60.0).floor() as i64;
    let s = sec % 60.0;
    format!("{}:{:04.1}", m, s)
}

impl App {
    pub fn new() -> Self {
        let lang = match load_setting("lang.txt").as_deref() {
            Some("en") => Lang::En,
            _ => Lang::Tr,
        };
        let presets = presets();
        let preset_idx = presets
            .iter()
            .position(|p| p.id == "df_voice_clean")
            .unwrap_or(0);
        let save_dir = load_setting("save_dir.txt").map(PathBuf::from);
        let mut app = Self {
            lang,
            presets,
            preset_idx,
            noise: 100.0,
            highpass: 80.0,
            voice: 100.0,
            normalize: true,
            loudnorm: -16.0,
            eq: [0.0; 5],
            file_path: None,
            file_name: String::new(),
            file_size: 0,
            input_peaks: Vec::new(),
            input_duration: 0.0,
            output_path: None,
            output_peaks: Vec::new(),
            output_duration: 0.0,
            output_filename: String::new(),
            active_tab: Tab::Input,
            player: Player::new(),
            volume: 100.0,
            loop_enabled: false,
            range_sel: None,
            range_anchor: None,
            dragging_eq: None,
            seeking: false,
            busy: false,
            job_rx: None,
            status: String::new(),
            status_kind: StatusKind::Normal,
            save_dir,
        };
        app.apply_preset(preset_idx);
        app.check_health();
        app
    }

    fn t(&self, tr: &'static str, en: &'static str) -> &'static str {
        self.lang.s(tr, en)
    }

    fn preset(&self) -> &Preset {
        &self.presets[self.preset_idx]
    }

    fn preset_name(&self, p: &Preset) -> &'static str {
        match self.lang {
            Lang::En => p.name_en,
            Lang::Tr => p.name_tr,
        }
    }

    fn preset_note(&self, p: &Preset) -> &'static str {
        match self.lang {
            Lang::En => p.note_en,
            Lang::Tr => p.note_tr,
        }
    }

    fn engine_display(&self) -> &'static str {
        match self.preset().engine {
            "resemble" => "Resemble Enhance",
            "dpdfnet" => "DPDFNet",
            _ => "DeepFilterNet",
        }
    }

    fn set_status(&mut self, msg: String, kind: StatusKind) {
        self.status = msg;
        self.status_kind = kind;
    }

    fn check_health(&mut self) {
        let h = engine::health();
        let ok = h.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
        let has_python = h.get("hasPython").and_then(|v| v.as_bool()).unwrap_or(false);
        if !ok {
            self.set_status(
                self.t(
                    "FFmpeg veya model bulunamadı. server.mjs içindeki yolları kontrol edin.",
                    "FFmpeg or model not found. Check the paths in server.mjs.",
                )
                .to_string(),
                StatusKind::Err,
            );
        } else if !has_python {
            self.set_status(
                self.t(
                    "Hazır. (Resemble ve DPDFNet için Python bulunamadı)",
                    "Ready. (Python not found for Resemble / DPDFNet)",
                )
                .to_string(),
                StatusKind::Err,
            );
        }
    }

    fn apply_preset(&mut self, idx: usize) {
        if idx >= self.presets.len() {
            return;
        }
        self.preset_idx = idx;
        let p = self.presets[idx].clone();
        self.noise = p.noise as f32;
        self.highpass = p.highpass as f32;
        self.voice = p.voice as f32;
        self.normalize = p.normalize;
        self.loudnorm = -16.0;
        let name = self.preset_name(&p).to_string();
        let note = self.preset_note(&p).to_string();
        self.set_status(
            format!(
                "{} {}{}",
                self.t("Preset uygulandı:", "Preset applied:"),
                name,
                if note.is_empty() {
                    String::new()
                } else {
                    format!(" - {}", note)
                }
            ),
            StatusKind::Ok,
        );
    }

    fn active_duration(&self) -> f64 {
        match self.active_tab {
            Tab::Output if self.output_duration > 0.0 => self.output_duration,
            _ => self.input_duration,
        }
    }

    fn load_file(&mut self, path: PathBuf) {
        self.player.stop();
        self.range_sel = None;
        self.range_anchor = None;
        self.dragging_eq = None;
        self.seeking = false;
        self.output_path = None;
        self.output_peaks.clear();
        self.output_duration = 0.0;
        self.output_filename.clear();

        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "audio".to_string());
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);

        match decode_waveform(&path) {
            Ok((samples, dur)) => {
                self.input_peaks = compute_peaks(&samples, 900);
                self.input_duration = dur;
            }
            Err(e) => {
                self.input_peaks.clear();
                self.input_duration = 0.0;
                self.set_status(
                    format!(
                        "{}: {}",
                        self.t(
                            "Dalga formu önizlemesi oluşturulamadı ama dosya oynatılabilir",
                            "Waveform preview failed, but the file can still play"
                        ),
                        e
                    ),
                    StatusKind::Err,
                );
            }
        }

        if let Err(e) = self.player.load(&path) {
            self.set_status(e, StatusKind::Err);
        }
        if self.input_duration <= 0.0 {
            self.input_duration = self.player.duration;
        }

        self.file_path = Some(path);
        self.file_name = name;
        self.file_size = size;
        self.active_tab = Tab::Input;
        if self.status_kind != StatusKind::Err {
            self.set_status(
                self.t(
                    "Dosya hazır. Waveform üzerinde tıklayıp dinleyebilir, sonra \"Sesi Temizle\"ye basabilirsiniz.",
                    "File ready. Click the waveform to listen, then press \"Clean Audio\".",
                )
                .to_string(),
                StatusKind::Ok,
            );
        }
    }

    fn set_tab(&mut self, tab: Tab) {
        if tab == self.active_tab {
            return;
        }
        let was_playing = self.player.is_playing();
        let pos = self.player.position;
        self.active_tab = tab;
        let target = match tab {
            Tab::Input => self.file_path.clone(),
            Tab::Output => self.output_path.clone(),
            Tab::Info => None,
        };
        if let Some(path) = target {
            if self.player.load(&path).is_ok() {
                self.player.seek(pos);
                if was_playing {
                    self.player.play();
                }
            }
        }
    }

    fn poll_job(&mut self) {
        let mut done: Option<Result<engine::EnhanceOut, String>> = None;
        let mut disconnected = false;
        if let Some(rx) = &self.job_rx {
            match rx.try_recv() {
                Ok(v) => done = Some(v),
                Err(TryRecvError::Disconnected) => disconnected = true,
                Err(TryRecvError::Empty) => {}
            }
        }
        if done.is_none() && !disconnected {
            return;
        }
        self.job_rx = None;
        self.busy = false;
        match done {
            Some(Ok(out)) => {
                let tmp = std::env::temp_dir().join("dialogue-clean");
                let _ = std::fs::create_dir_all(&tmp);
                let ext = Path::new(&out.filename)
                    .extension()
                    .map(|e| e.to_string_lossy().to_string())
                    .unwrap_or_else(|| "wav".to_string());
                let path = tmp.join(format!("{}-out.{}", Uuid::new_v4(), ext));
                match std::fs::write(&path, &out.data) {
                    Ok(()) => {
                        self.output_filename = out.filename.clone();
                        match decode_waveform(&path) {
                            Ok((samples, dur)) => {
                                self.output_peaks = compute_peaks(&samples, 900);
                                self.output_duration = dur;
                            }
                            Err(_) => {
                                self.output_peaks.clear();
                                self.output_duration = 0.0;
                            }
                        }
                        self.output_path = Some(path.clone());
                        self.active_tab = Tab::Output;
                        let _ = self.player.load(&path);
                        let start = self
                            .range_sel
                            .map(|(a, _)| a)
                            .unwrap_or(0.0);
                        self.player.seek(start);
                        self.player.play();
                        let engine_name = self.engine_display().to_string();
                        self.set_status(
                            format!(
                                "{} ({}). {}",
                                self.t("Hazır", "Ready"),
                                engine_name,
                                self.t(
                                    "Çıktıyı dinleyebilir veya kaydedebilirsiniz.",
                                    "Listen to or save the output."
                                )
                            ),
                            StatusKind::Ok,
                        );
                    }
                    Err(e) => self.set_status(e.to_string(), StatusKind::Err),
                }
            }
            Some(Err(e)) => {
                // Motor gerçekten çalışmadıysa bunu açıkça göster (gain-only ile karıştırılmasın)
                self.output_path = None;
                self.output_peaks.clear();
                self.output_duration = 0.0;
                self.output_filename.clear();
                self.set_status(format!("{}: {}", self.t("Hata", "Error"), e), StatusKind::Err)
            }
            None => {
                if disconnected {
                    self.set_status(
                        self.t("İşlem kesildi.", "Processing was interrupted.").to_string(),
                        StatusKind::Err,
                    );
                }
            }
        }
    }

    fn start_enhance(&mut self) {
        if self.busy {
            return;
        }
        let Some(path) = self.file_path.clone() else {
            self.set_status(
                self.t("Lütfen bir ses dosyası seçin.", "Please select an audio file.").to_string(),
                StatusKind::Err,
            );
            return;
        };
        let preset = self.preset().clone();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                self.set_status(e.to_string(), StatusKind::Err);
                return;
            }
        };
        if bytes.is_empty() {
            self.set_status(self.t("Boş dosya", "Empty file").to_string(), StatusKind::Err);
            return;
        }
        if bytes.len() > 200 * 1024 * 1024 {
            self.set_status(
                self.t("Dosya çok büyük (max 200MB)", "File too large (max 200MB)").to_string(),
                StatusKind::Err,
            );
            return;
        }
        let file_name = self.file_name.clone();
        let mut mix = (self.noise as f64 / 100.0).clamp(0.0, 1.0);
        if preset.engine == "resemble" && preset.id != "resemble_safe" {
            // Temizleme dışı manuel seçimde de karışım üst sınırı preset üzerinden korunur.
            mix = mix.min(1.0);
        }
        let eq_gains = self
            .eq
            .iter()
            .map(|g| g.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let (mute_a, mute_b) = match self.range_sel {
            Some((a, b)) if b > a => (a, b),
            _ => (-1.0, -1.0),
        };
        let params = json!({
            "engine": preset.engine,
            "mix": mix,
            "highpass": self.highpass as f64,
            "lowpass": 0,
            "normalize": self.normalize,
            "loudnorm_i": self.loudnorm,
            "output_gain": self.voice as f64 / 100.0,
            "format": "wav",
            "df_postfilter": preset.df_postfilter,
            "df_atten": preset.df_atten,
            "df_beta": preset.df_beta,
            "resemble_lambd": preset.resemble_lambd,
            "resemble_denoise_only": preset.resemble_denoise_only,
            "resemble_nfe": preset.resemble_nfe,
            "resemble_tau": preset.resemble_tau,
            "dpdfnet_attn": preset.dpdf_atten,
            "gate": preset.gate_db,
            "gate_ratio": preset.gate_ratio,
            "eq_gains": eq_gains,
            "mute_a": mute_a,
            "mute_b": mute_b,
        });
        let engine_name = match preset.engine {
            "resemble" => "Resemble Enhance",
            "dpdfnet" => "DPDFNet",
            _ => "DeepFilterNet",
        };
        self.set_status(
            format!(
                "{} {}...",
                engine_name,
                self.t("işliyor", "processing")
            ),
            StatusKind::Busy,
        );
        self.busy = true;
        let (tx, rx) = mpsc::channel();
        self.job_rx = Some(rx);
        std::thread::spawn(move || {
            let result = engine::enhance_file(&params, &file_name, &bytes);
            let _ = tx.send(result);
        });
    }

    fn pick_save_dialog(&self, suggested: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_file_name(suggested)
            .save_file()
    }

    fn save_output(&mut self, force_dialog: bool) {
        let Some(src) = self.output_path.clone() else {
            return;
        };
        let suggested = if self.output_filename.is_empty() {
            "temiz.wav".to_string()
        } else {
            self.output_filename.clone()
        };
        let dest_opt = if force_dialog {
            self.pick_save_dialog(&suggested)
        } else if let Some(dir) = &self.save_dir {
            Some(dir.join(&suggested))
        } else {
            self.pick_save_dialog(&suggested)
        };
        let Some(dest) = dest_opt else { return };
        match std::fs::copy(&src, &dest) {
            Ok(_) => {
                if let Some(parent) = dest.parent() {
                    self.save_dir = Some(parent.to_path_buf());
                    save_setting("save_dir.txt", &parent.to_string_lossy());
                }
                self.set_status(
                    format!(
                        "{}: {}",
                        self.t("Kaydedildi", "Saved"),
                        dest.to_string_lossy()
                    ),
                    StatusKind::Ok,
                );
            }
            Err(e) => self.set_status(e.to_string(), StatusKind::Err),
        }
    }

    fn waveform(&mut self, ui: &mut Ui) {
        let width = ui.available_width().max(240.0);
        // Web sürümü: .screen 360px sabit; altında aralık ipucu + player satırı (~72px) için yer ayır.
        let available = ui.available_height();
        let height = if available.is_finite() && available > 40.0 {
            (available - 72.0).clamp(180.0, 480.0)
        } else {
            360.0
        };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(18, 22, 24));
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, col((58, 65, 69))),
            egui::StrokeKind::Inside,
        );
        // Dekoratif ızgara (.screen-grid): her yüksekliğin %20'si yatay, %12.5'i dikey
        {
            let grid_col = Color32::from_rgba_unmultiplied(255, 255, 255, 9);
            let mut x = rect.left() + rect.width() / 8.0;
            while x < rect.right() {
                let p = Pos2::new(x, rect.top());
                painter.line_segment([p, Pos2::new(x, rect.bottom())], Stroke::new(1.0, grid_col));
                x += rect.width() / 8.0;
            }
            let mut y = rect.top() + rect.height() / 5.0;
            while y < rect.bottom() {
                painter.line_segment(
                    [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                    Stroke::new(1.0, grid_col),
                );
                y += rect.height() / 5.0;
            }
        }

        let duration = self.active_duration();
        let shift = ui.input(|i| i.modifiers.shift);
        let pointer = ui.input(|i| i.pointer.interact_pos());

        // EQ nokta konumları (etkileşim + çizim aynı koordinatları kullanır)
        let eq_points: Vec<Pos2> = if self.active_tab != Tab::Info {
            let mid = rect.center().y;
            let amp = rect.height() * 0.35;
            engine::EQ_FREQS
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let lo = 40f64.log10();
                    let hi = 18000f64.log10();
                    let x = ((f.log10() - lo) / (hi - lo)) as f32;
                    let g = self.eq[i] as f32;
                    Pos2::new(
                        rect.left() + x * rect.width(),
                        mid - (g / 12.0) * amp,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };

        let time_at = |pos: Pos2| -> f64 {
            if duration <= 0.0 {
                return 0.0;
            }
            let ratio = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            ratio as f64 * duration
        };

        if response.drag_started() {
            if let Some(pos) = pointer {
                if shift {
                    let t = time_at(pos);
                    self.range_anchor = Some(t);
                    self.range_sel = Some((t, t));
                } else if self.active_tab != Tab::Info {
                    let mut hit: Option<usize> = None;
                    for (i, p) in eq_points.iter().enumerate() {
                        if pos.distance(*p) <= 16.0 {
                            hit = Some(i);
                            break;
                        }
                    }
                    if let Some(idx) = hit {
                        self.dragging_eq = Some(idx);
                        let mid = rect.center().y;
                        let amp = rect.height() * 0.35;
                        let g = (((mid - pos.y) / amp) * 12.0).round().clamp(-12.0, 12.0);
                        self.eq[idx] = g as f64;
                    } else if duration > 0.0 {
                        self.seeking = true;
                        self.player.seek(time_at(pos));
                    }
                } else if duration > 0.0 {
                    self.seeking = true;
                    self.player.seek(time_at(pos));
                }
            }
        }

        if response.dragged() {
            if let Some(pos) = pointer {
                if let Some(idx) = self.dragging_eq {
                    let mid = rect.center().y;
                    let amp = rect.height() * 0.35;
                    let g = (((mid - pos.y) / amp) * 12.0).round().clamp(-12.0, 12.0);
                    self.eq[idx] = g as f64;
                } else if let Some(anchor) = self.range_anchor {
                    let t = time_at(pos);
                    self.range_sel = Some((anchor.min(t), anchor.max(t)));
                } else if self.seeking {
                    self.player.seek(time_at(pos));
                }
            }
        }

        if response.clicked() && duration > 0.0 && self.dragging_eq.is_none() && !shift {
            if let Some(pos) = pointer {
                let near_eq = self.active_tab != Tab::Info
                    && eq_points.iter().any(|p| pos.distance(*p) <= 16.0);
                if !near_eq {
                    self.player.seek(time_at(pos));
                }
            }
        }

        if response.drag_stopped() {
            self.dragging_eq = None;
            self.range_anchor = None;
            self.seeking = false;
        }

        if self.active_tab == Tab::Info {
            self.draw_info(&painter, rect);
            self.draw_playhead(&painter, rect);
            return;
        }

        // Zaman cetveli
        if duration > 0.0 {
            let steps = [0.5f64, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0];
            let mut step = steps[steps.len() - 1];
            for s in steps {
                if duration / s <= 12.0 {
                    step = s;
                    break;
                }
            }
            let mut t = 0.0;
            while t <= duration + 0.001 {
                let x = rect.left() + (t / duration) as f32 * rect.width();
                painter.line_segment(
                    [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
                );
                painter.text(
                    Pos2::new(x, rect.top() + 27.0),
                    Align2::CENTER_CENTER,
                    fmt_time(t),
                    FontId::new(9.0, FontFamily::Monospace),
                    Color32::from_rgb(119, 130, 138),
                );
                t += step;
            }
        }

        let mid = rect.center().y;
        painter.line_segment(
            [Pos2::new(rect.left(), mid), Pos2::new(rect.right(), mid)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
        );

        let draw_peaks = |peaks: &[f32], color: Color32, width_px: f32| {
            if peaks.is_empty() {
                return;
            }
            let half = rect.height() * 0.44;
            for (i, peak) in peaks.iter().enumerate() {
                let ratio = if peaks.len() > 1 {
                    i as f32 / (peaks.len() - 1) as f32
                } else {
                    0.0
                };
                let x = rect.left() + ratio * rect.width();
                let h = (*peak).clamp(0.01, 1.0) * half;
                painter.line_segment(
                    [Pos2::new(x, mid - h), Pos2::new(x, mid + h)],
                    Stroke::new(width_px, color),
                );
            }
        };

        match self.active_tab {
            Tab::Input => {
                draw_peaks(&self.input_peaks, Color32::from_rgb(127, 211, 166), 1.4);
                if !self.output_peaks.is_empty() {
                    draw_peaks(
                        &self.output_peaks,
                        Color32::from_rgba_unmultiplied(240, 163, 90, 110),
                        1.0,
                    );
                }
            }
            Tab::Output => {
                if !self.output_peaks.is_empty() {
                    draw_peaks(&self.output_peaks, Color32::from_rgb(127, 211, 166), 1.4);
                    draw_peaks(
                        &self.input_peaks,
                        Color32::from_rgba_unmultiplied(143, 163, 154, 70),
                        1.0,
                    );
                } else {
                    draw_peaks(&self.input_peaks, Color32::from_rgba_unmultiplied(143, 163, 154, 120), 1.2);
                }
            }
            Tab::Info => {}
        }

        if let Some((a, b)) = self.range_sel {
            if duration > 0.0 && b > a {
                let x1 = rect.left() + (a / duration) as f32 * rect.width();
                let x2 = rect.left() + (b / duration) as f32 * rect.width();
                painter.rect_filled(
                    Rect::from_two_pos(Pos2::new(x1, rect.top()), Pos2::new(x2, rect.bottom())),
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(240, 163, 90, 36),
                );
                let stroke = Stroke::new(1.5, Color32::from_rgba_unmultiplied(240, 163, 90, 220));
                painter.line_segment([Pos2::new(x1, rect.top()), Pos2::new(x1, rect.bottom())], stroke);
                painter.line_segment([Pos2::new(x2, rect.top()), Pos2::new(x2, rect.bottom())], stroke);
            }
        }

        self.draw_eq(&painter, rect, &eq_points);
        self.draw_playhead(&painter, rect);
        self.draw_wave_labels(&painter, rect);

        if self.input_peaks.is_empty() && self.output_peaks.is_empty() {
            self.draw_empty_state(&painter, rect);
        }
    }

    fn draw_eq(&self, painter: &egui::Painter, rect: Rect, points: &[Pos2]) {
        if points.len() != 5 {
            return;
        }
        let mid = rect.center().y;
        let colors = [
            Color32::from_rgb(126, 182, 230),
            Color32::from_rgb(127, 211, 166),
            Color32::from_rgb(216, 196, 106),
            Color32::from_rgb(240, 163, 90),
            Color32::from_rgb(224, 122, 106),
        ];
        let sample = |a: Pos2, b: Pos2, c: Pos2, d: Pos2, t: f32| -> Pos2 {
            let t2 = t * t;
            let t3 = t2 * t;
            Pos2::new(
                0.5 * ((2.0 * b.x) + (-a.x + c.x) * t + (2.0 * a.x - 5.0 * b.x + 4.0 * c.x - d.x) * t2 + (-a.x + 3.0 * b.x - 3.0 * c.x + d.x) * t3),
                0.5 * ((2.0 * b.y) + (-a.y + c.y) * t + (2.0 * a.y - 5.0 * b.y + 4.0 * c.y - d.y) * t2 + (-a.y + 3.0 * b.y - 3.0 * c.y + d.y) * t3)
            )
        };

        let mut sampled: Vec<Pos2> = Vec::new();
        sampled.push(Pos2::new(rect.left(), points[0].y));
        for seg in 0usize..4 {
            let p0 = points[seg.saturating_sub(1)];
            let p1 = points[seg];
            let p2 = points[seg + 1];
            let p3 = points[(seg + 2).min(4)];
            for k in 0..16 {
                sampled.push(sample(p0, p1, p2, p3, k as f32 / 16.0));
            }
        }
        sampled.push(points[4]);
        sampled.push(Pos2::new(rect.right(), points[4].y));

        for pair in sampled.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let seg = if b.x <= points[0].x {
                0
            } else if b.x >= points[4].x {
                4
            } else {
                let mut s = 0;
                for i in 0..4 {
                    if b.x >= points[i].x && b.x <= points[i + 1].x {
                        s = i;
                        break;
                    }
                }
                s
            };
            painter.line_segment([a, b], Stroke::new(2.0, colors[seg]));
            painter.line_segment(
                [a, Pos2::new(a.x, mid)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(216, 196, 106, 28)),
            );
        }

        for (i, p) in points.iter().enumerate() {
            painter.circle_filled(*p, 7.0, colors[i]);
            painter.circle_stroke(*p, 7.0, Stroke::new(1.5, Color32::from_white_alpha(230)));
            let label = if engine::EQ_FREQS[i] >= 1000.0 {
                format!("{}k", (engine::EQ_FREQS[i] / 1000.0) as i64)
            } else {
                format!("{}", engine::EQ_FREQS[i] as i64)
            };
            let y = (p.y + 20.0).clamp(rect.top() + 14.0, rect.bottom() - 6.0);
            painter.text(
                Pos2::new(p.x, y),
                Align2::CENTER_CENTER,
                label,
                FontId::new(10.0, FontFamily::Monospace),
                colors[i],
            );
        }
    }

    fn draw_playhead(&self, painter: &egui::Painter, rect: Rect) {
        let duration = self.active_duration();
        if duration <= 0.0 {
            return;
        }
        let ratio = (self.player.position / duration).clamp(0.0, 1.0) as f32;
        let x = rect.left() + ratio * rect.width();
        painter.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(216, 196, 106, 230)),
        );
        let tx = x.clamp(rect.left() + 6.0, rect.right() - 6.0);
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(tx - 6.0, rect.top()),
                Pos2::new(tx + 6.0, rect.top()),
                Pos2::new(tx, rect.top() + 10.0),
            ],
            Color32::from_rgb(216, 196, 106),
            Stroke::new(1.0, Color32::from_black_alpha(120)),
        ));
    }

    fn draw_wave_labels(&self, painter: &egui::Painter, rect: Rect) {
        let left = match self.active_tab {
            Tab::Output => "CLEAN OUTPUT",
            _ => "INPUT WAVEFORM",
        };
        let right = if self.player.is_playing() { "PLAYING" } else { "PAUSED" };
        painter.text(
            Pos2::new(rect.left() + 10.0, rect.top() + 12.0),
            Align2::LEFT_CENTER,
            left,
            FontId::new(10.0, FontFamily::Monospace),
            Color32::from_rgb(127, 138, 144),
        );
        painter.text(
            Pos2::new(rect.right() - 10.0, rect.top() + 12.0),
            Align2::RIGHT_CENTER,
            right,
            FontId::new(10.0, FontFamily::Monospace),
            Color32::from_rgb(127, 138, 144),
        );
    }

    fn draw_empty_state(&self, painter: &egui::Painter, rect: Rect) {
        let c = rect.center();
        let icon_color = Color32::from_rgba_unmultiplied(127, 211, 166, 90);
        let cx = c.x;
        let top = c.y - 82.0;
        painter.line_segment(
            [Pos2::new(cx, top + 26.0), Pos2::new(cx, top + 2.0)],
            Stroke::new(3.0, icon_color),
        );
        painter.line_segment(
            [Pos2::new(cx - 9.0, top + 11.0), Pos2::new(cx, top + 2.0)],
            Stroke::new(3.0, icon_color),
        );
        painter.line_segment(
            [Pos2::new(cx + 9.0, top + 11.0), Pos2::new(cx, top + 2.0)],
            Stroke::new(3.0, icon_color),
        );
        painter.line_segment(
            [Pos2::new(cx - 15.0, top + 26.0), Pos2::new(cx - 15.0, top + 32.0)],
            Stroke::new(3.0, icon_color),
        );
        painter.line_segment(
            [Pos2::new(cx - 15.0, top + 32.0), Pos2::new(cx + 15.0, top + 32.0)],
            Stroke::new(3.0, icon_color),
        );
        painter.line_segment(
            [Pos2::new(cx + 15.0, top + 32.0), Pos2::new(cx + 15.0, top + 26.0)],
            Stroke::new(3.0, icon_color),
        );
        let lines: Vec<&str> = match self.lang {
            Lang::En => vec![
                "Select an audio file. The input waveform will appear here; compare the",
                "clean output after processing.",
            ],
            Lang::Tr => vec![
                "Bir ses dosyası seçin. Giriş dalga formu burada görünecek, işlem",
                "sonrası temiz çıkışı karşılaştırabilirsiniz.",
            ],
        };
        for (i, line) in lines.iter().enumerate() {
            painter.text(
                Pos2::new(cx, c.y - 34.0 + i as f32 * 18.0),
                Align2::CENTER_CENTER,
                *line,
                FontId::new(12.0, FontFamily::Proportional),
                Color32::from_rgb(195, 208, 199),
            );
        }
    }

    fn draw_info(&self, painter: &egui::Painter, rect: Rect) {
        let en = self.lang == Lang::En;
        let lines = vec![
            format!("{}: {}", if en { "ENGINE" } else { "MOTOR" }, self.engine_display()),
            format!("{}: {}%", if en { "NOISE" } else { "GÜRÜLTÜ" }, self.noise as i64),
            format!("{}: {} Hz", if en { "LOW CUT" } else { "DİP KES" }, self.highpass as i64),
            format!("{}: {}%", if en { "VOLUME" } else { "SES" }, self.voice as i64),
            format!(
                "NORMALIZE: {}",
                if self.normalize {
                    format!("{} {} dB", if en { "On (loudnorm)" } else { "Açık (loudnorm)" }, self.loudnorm)
                } else if en {
                    "Off".to_string()
                } else {
                    "Kapalı".to_string()
                }
            ),
            format!("{}: {}", if en { "FILE" } else { "DOSYA" }, if self.file_name.is_empty() { "-".to_string() } else { self.file_name.clone() }),
        ];
        for (i, line) in lines.iter().enumerate() {
            painter.text(
                Pos2::new(rect.left() + 24.0, rect.top() + 36.0 + i as f32 * 26.0),
                Align2::LEFT_CENTER,
                line.clone(),
                FontId::new(13.0, FontFamily::Monospace),
                Color32::from_rgb(159, 176, 168),
            );
        }
    }

    fn range_info_text(&self) -> String {
        match self.range_sel {
            Some((a, b)) if b > a => {
                if self.lang == Lang::En {
                    format!(
                        "Range: {} - {} ({:.1} s) · muted in cleanup",
                        fmt_mmss_tenth(a),
                        fmt_mmss_tenth(b),
                        b - a
                    )
                } else {
                    format!(
                        "Aralık: {} - {} ({:.1} sn) · temizlikte sessiz",
                        fmt_mmss_tenth(a),
                        fmt_mmss_tenth(b),
                        b - a
                    )
                }
            }
            _ => {
                if self.lang == Lang::En {
                    "Shift + drag to select a range · Timecode above".to_string()
                } else {
                    "Aralık seçmek için Shift + sürükle · Zaman kodu üstte".to_string()
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_job();
        let range_for_player = self.range_sel;
        self.player.tick(range_for_player);

        // Sürükle-bırak dosya
        let dropped: Vec<PathBuf> = ctx
            .input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| Some(f.path().to_path_buf()))
                    .collect()
            });
        if let Some(path) = dropped.into_iter().next() {
            self.load_file(path);
        }

        if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.player.toggle();
        }

        if self.busy || self.player.is_playing() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        // --- Özel başlık çubuğu (HTML .plugin-header birebir) ---
        egui::Panel::top("titlebar")
            .frame(
                egui::Frame::new()
                    .fill(col((45, 51, 55)))
                    .stroke(Stroke::new(1.0, col((58, 64, 68))))
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    // Sürükleme alanı: başlığın sol yarısı (logo + boşluk)
                    let (drag_rect, drag_resp) = ui.allocate_exact_size(
                        Vec2::new((ui.available_width() * 0.55).max(220.0), 38.0),
                        Sense::click_and_drag(),
                    );
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
                    }
                    let p = ui.painter_at(drag_rect);
                    // Logo waveform'i (HTML'deki barlar)
                    let bars = [
                        (8.0, 8.0, 3.0, 8.0, C_ACCENT),
                        (14.0, 5.0, 3.0, 14.0, C_ACCENT),
                        (20.0, 2.0, 3.0, 20.0, C_ACCENT),
                        (26.0, 6.0, 3.0, 12.0, C_GREEN),
                        (32.0, 3.5, 3.0, 17.0, C_GREEN),
                        (38.0, 7.5, 2.5, 9.0, C_GREEN),
                    ];
                    for (x, y, wbar, hbar, c) in bars {
                        p.rect_filled(
                            Rect::from_min_size(
                                drag_rect.min + Vec2::new(x, y + 0.0),
                                Vec2::new(wbar, hbar),
                            ),
                            CornerRadius::same(1),
                            col(c),
                        );
                    }
                    p.text(
                        drag_rect.min + Vec2::new(46.0, 2.0),
                        Align2::LEFT_TOP,
                        "Dialogue Clean".to_uppercase(),
                        FontId::new(15.0, FontFamily::Proportional),
                        Color32::from_rgb(240, 242, 243),
                    );
                    p.text(
                        drag_rect.min + Vec2::new(46.0, 20.0),
                        Align2::LEFT_TOP,
                        self.t("GÜRÜLTÜ AZALTMA ARACI", "NOISE REDUCTION TOOL"),
                        FontId::new(9.5, FontFamily::Proportional),
                        Color32::from_rgb(159, 176, 168),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_btn = egui::Button::new(egui::RichText::new("X").size(13.0))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(4));
                        if ui.add_sized([42.0, 36.0], close_btn).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let min_btn = egui::Button::new(egui::RichText::new("-").size(14.0))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE);
                        if ui.add_sized([42.0, 36.0], min_btn).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        let reset_btn = egui::Button::new(egui::RichText::new("R").size(12.0))
                            .fill(col((26, 30, 32)))
                            .stroke(Stroke::new(1.0, col((58, 64, 68))));
                        if ui.add_sized([30.0, 30.0], reset_btn).clicked() {
                            let idx = self
                                .presets
                                .iter()
                                .position(|p| p.id == "df_voice_clean")
                                .unwrap_or(0);
                            self.apply_preset(idx);
                        }
                        let label = if self.lang == Lang::En { "TR".to_string() } else { "EN".to_string() };
                        let lang_btn = egui::Button::new(egui::RichText::new(label).strong().size(11.0))
                            .fill(col((26, 30, 32)))
                            .stroke(Stroke::new(1.0, col((58, 64, 68))));
                        if ui.add_sized([30.0, 30.0], lang_btn).clicked() {
                            self.lang = self.lang.other();
                            save_setting("lang.txt", self.lang.code());
                            let idx = self.preset_idx;
                            self.apply_preset(idx);
                        }
                    });
                });
            });

        // --- Sağ panel (.side birebir: koyu, ince çizgi, 20px iç boşluk) ---
        egui::Panel::right("side")
            .default_size(320.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(col((29, 33, 36)))
                    .stroke(Stroke::new(1.0, col((51, 57, 61))))
                    .inner_margin(egui::Margin::symmetric(18, 20)),
            )
            .show_inside(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;

                // Çıkış paneli (panel-box)
                egui::Frame::group(ui.style())
                    .fill(col((23, 27, 29)))
                    .stroke(Stroke::new(1.0, col((47, 54, 57))))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(self.t("ÇIKIŞ", "OUTPUT"))
                                .small()
                                .color(Color32::from_rgb(220, 227, 231)),
                        );
                        ui.add_space(4.0);
                        let clean_text = self.t("Sesi Temizle", "Clean Audio");
                        let btn = egui::Button::new(egui::RichText::new(clean_text).strong().size(13.0))
                            .fill(col((20, 24, 26)))
                            .stroke(Stroke::new(1.0, col((58, 66, 70))));
                        if ui.add_sized([ui.available_width(), 42.0], btn).clicked() {
                            self.start_enhance();
                        }
                        if self.busy {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(self.t("İşleniyor...", "Processing..."));
                            });
                        }
                        if self.output_path.is_some() {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 54.0).max(80.0);
                                let save_btn = egui::Button::new(egui::RichText::new(self.t("Kaydet", "Save")))
                                    .fill(col((26, 31, 33)))
                                    .stroke(Stroke::new(1.0, col((74, 85, 90))));
                                if ui.add_sized([w, 34.0], save_btn).clicked() {
                                    self.save_output(false);
                                }
                                let more_btn = egui::Button::new(egui::RichText::new("..."))
                                    .fill(col((26, 31, 33)))
                                    .stroke(Stroke::new(1.0, col((74, 85, 90))));
                                if ui.add_sized([46.0, 34.0], more_btn).clicked() {
                                    self.save_output(true);
                                }
                            });
                        }
                    });

                // Durum (status) — HTML'deki gibi ince üst çizgi + renkli metin
                let color = match self.status_kind {
                    StatusKind::Ok => Color32::from_rgb(142, 216, 173),
                    StatusKind::Err => Color32::from_rgb(240, 154, 141),
                    StatusKind::Busy => Color32::from_rgb(216, 196, 106),
                    StatusKind::Normal => Color32::from_rgb(170, 180, 186),
                };
                ui.separator();
                ui.label(egui::RichText::new(&self.status).size(12.0).color(color));
                // Meter (ince bar)
                let meter_w = ui.available_width();
                let (meter_rect, _) = ui.allocate_exact_size(Vec2::new(meter_w, 6.0), Sense::hover());
                let painter = ui.painter_at(meter_rect);
                painter.rect_filled(
                    meter_rect,
                    CornerRadius::same(99),
                    col((15, 18, 19)),
                );
                painter.rect_stroke(
                    meter_rect,
                    CornerRadius::same(99),
                    Stroke::new(1.0, col((45, 52, 56))),
                    egui::StrokeKind::Inside,
                );
                let fill_w = if self.busy { meter_rect.width() * 0.65 } else { 0.0 };
                if fill_w > 0.0 {
                    let fill_rect = Rect::from_min_size(
                        meter_rect.min,
                        Vec2::new(fill_w, meter_rect.height()),
                    );
                    painter.rect_filled(fill_rect, CornerRadius::same(99), col(C_GREEN));
                }

                ui.add_space(2.0);
                ui.separator();
                let note = self.preset_note(self.preset()).to_string();
                ui.label(egui::RichText::new(note).size(11.0).color(Color32::from_rgb(154, 164, 170)));
                if let Some(path) = &self.file_path {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}: {} ({:.2} MB)",
                            self.t("Dosya", "File"),
                            path.file_name().unwrap_or_default().to_string_lossy(),
                            self.file_size as f64 / 1024.0 / 1024.0
                        ))
                        .size(11.0)
                        .color(Color32::from_rgb(154, 164, 170)),
                    );
                }
            });

        // --- Merkez (.display-wrap birebir: kömür gradyan, 20px iç boşluk) ---
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(col((29, 33, 36)))
                    .inner_margin(egui::Margin::same(20)),
            )
            .show_inside(ui, |ui| {
            ui.set_min_width(0.0);
            ui.set_min_height(0.0);
            ui.horizontal(|ui| {
                for (tab, tr, en) in [
                    (Tab::Input, "Giriş Sinyali", "Input Signal"),
                    (Tab::Output, "Temiz Çıkış", "Clean Output"),
                    (Tab::Info, "Ayar Özeti", "Settings Summary"),
                ] {
                    let selected = self.active_tab == tab;
                    let fill = if selected {
                        Color32::from_rgb(32, 38, 40)
                    } else {
                        Color32::from_rgb(20, 23, 25)
                    };
                    let txt_color = if selected {
                        Color32::from_rgb(234, 240, 242)
                    } else {
                        Color32::from_rgb(143, 153, 158)
                    };
                    let border_col = if selected {
                        match tab {
                            Tab::Input => col(C_GREEN),
                            Tab::Output => col(C_ORANGE),
                            Tab::Info => col((126, 182, 230)),
                        }
                    } else {
                        col((52, 58, 62))
                    };
                    let btn = egui::Button::new(
                        egui::RichText::new(self.t(tr, en))
                            .color(txt_color)
                            .size(11.0),
                    )
                    .fill(fill)
                    .stroke(Stroke::new(1.0, border_col))
                    .corner_radius(CornerRadius::same(4));
                    if ui.add(btn).clicked() {
                        self.set_tab(tab);
                    }
                }

                ui.label(
                    egui::RichText::new(self.t("PRESET", "PRESET"))
                        .small()
                        .color(col((102, 112, 117))),
                );
                let mut selected_idx = self.preset_idx;
                let current = self.preset().clone();
                let current_color = tier_color(current.tier);
                let button_text = egui::RichText::new(self.preset_name(&current)).color(current_color);
                egui::ComboBox::from_id_salt("preset")
                    .selected_text(button_text)
                    .width(340.0)
                    .show_ui(ui, |ui| {
                        // Lejant (HTML .tier-legend)
                        ui.horizontal(|ui| {
                            for (label, tier) in [
                                (self.t("Hafif", "Light"), Tier::Light),
                                (self.t("Orta", "Medium"), Tier::Medium),
                                (self.t("Tam", "Full"), Tier::Full),
                            ] {
                                ui.label(egui::RichText::new(format!("● {}", label)).color(tier_color(tier)).small());
                            }
                        });
                        ui.separator();
                        for (i, p) in self.presets.iter().enumerate() {
                            let is_sel = i == selected_idx;
                            let txt_color = if is_sel {
                                col(C_ORANGE)
                            } else {
                                tier_color(p.tier)
                            };
                            let txt = egui::RichText::new(format!("● {}", self.preset_name(p))).color(txt_color);
                            if ui.selectable_value(&mut selected_idx, i, txt).changed() {
                                // seçim aşağıda apply_preset ile işlenir
                            }
                        }
                    });
                if selected_idx != self.preset_idx {
                    self.apply_preset(selected_idx);
                }
                if ui.button("<").clicked() {
                    let idx = (self.preset_idx + self.presets.len() - 1) % self.presets.len();
                    self.apply_preset(idx);
                }
                if ui.button(">").clicked() {
                    let idx = (self.preset_idx + 1) % self.presets.len();
                    self.apply_preset(idx);
                }
            });

            ui.horizontal(|ui| {
                let avail = ui.available_width();
                let dz_w = (avail * 0.58).max(260.0);
                let title = self.t("Ses dosyasını sürükleyip bırakın veya tıklayın", "Drag & drop an audio file or click");
                let sub = if self.file_name.is_empty() {
                    self.t("Dosya seçilmedi", "No file selected").to_string()
                } else {
                    self.file_name.clone()
                };
                let btn = egui::Button::new(egui::RichText::new(format!("{}\n{}", title, sub)).size(12.0))
                    .fill(col((23, 27, 29)))
                    .stroke(Stroke::new(1.0, col((74, 85, 90))))
                    .corner_radius(CornerRadius::same(8));
                if ui.add_sized([dz_w, 56.0], btn).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter(
                            "Audio",
                            &["wav", "mp3", "m4a", "ogg", "flac", "aac", "mp4", "wma", "aif", "aiff"],
                        )
                        .pick_file()
                    {
                        self.load_file(path);
                    }
                }

                ui.vertical(|ui| {
                    if !self.file_name.is_empty() {
                        ui.label(
                            egui::RichText::new(&self.file_name)
                                .small()
                                .color(Color32::from_rgb(154, 164, 170)),
                        );
                    }
                    ui.horizontal(|ui| {
                        let lbl = self.t("Norm", "Norm").to_string(); ui.checkbox(&mut self.normalize, lbl);
                        ui.label(self.t("Hedef", "Target"));
                        ui.allocate_ui_with_layout(
                            Vec2::new(150.0, 20.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(150.0);
                                ui.spacing_mut().slider_width = 150.0;
                                ui.add(
                                    egui::Slider::new(&mut self.loudnorm, -20.0..=-12.0)
                                        .show_value(false)
                                        .step_by(0.5),
                                )
                            },
                        );
                        ui.monospace(format!("{} dB", self.loudnorm));
                    });
                });
            });

            ui.add_space(6.0);
            self.waveform(ui);

            let range_text = self.range_info_text();
            let range_color = if self.range_sel.is_some() {
                Color32::from_rgb(240, 163, 90)
            } else {
                Color32::from_rgb(127, 138, 144)
            };
            ui.label(egui::RichText::new(range_text).color(range_color).small());

            ui.horizontal(|ui| {
                let playing = self.player.is_playing();
                let play_label = if playing { "|" } else { ">" };
                if ui.add_sized([52.0, 31.0], egui::Button::new(play_label)).clicked() {
                    if let Some((a, b)) = self.range_sel {
                        if b > a && (self.player.position < a || self.player.position >= b) {
                            self.player.seek(a);
                        }
                    }
                    self.player.toggle();
                }
                ui.monospace(fmt_time(self.player.position));
                let mut pos = self.player.position;
                let dur = self.active_duration().max(0.0);
                let seek_w = (ui.available_width() - 230.0).clamp(160.0, 460.0);
                let seek_resp = ui
                    .allocate_ui_with_layout(
                        Vec2::new(seek_w, 20.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(seek_w);
                            ui.spacing_mut().slider_width = seek_w;
                            ui.add(egui::Slider::new(&mut pos, 0.0..=dur.max(0.001)).show_value(false))
                        },
                    )
                    .inner;
                if seek_resp.changed() {
                    self.player.seek(pos);
                }
                ui.monospace(fmt_time(dur));
                ui.label(self.t("Ses", "Volume"));
                let mut vol = self.volume;
                let vol_changed = ui
                    .allocate_ui_with_layout(
                        Vec2::new(120.0, 20.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(120.0);
                            ui.spacing_mut().slider_width = 120.0;
                            ui.add(egui::Slider::new(&mut vol, 0.0..=100.0).show_value(false))
                        },
                    )
                    .inner
                    .changed();
                if vol_changed {
                    self.volume = vol;
                    self.player.set_volume(vol as f64 / 100.0);
                }
                let loop_fill = if self.loop_enabled {
                    Color32::from_rgb(47, 90, 63)
                } else {
                    Color32::from_rgb(20, 24, 26)
                };
                let loop_text_color = if self.loop_enabled {
                    Color32::from_rgb(217, 255, 233)
                } else {
                    Color32::from_rgb(143, 153, 158)
                };
                if ui
                    .add(egui::Button::new(egui::RichText::new("Loop").color(loop_text_color)).fill(loop_fill))
                    .clicked()
                {
                    self.loop_enabled = !self.loop_enabled;
                    self.player.loop_range = self.loop_enabled;
                }
            });
        });
    }
}




