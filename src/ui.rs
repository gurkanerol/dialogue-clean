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

enum EditUndo {
    Samples { output: bool, before: Vec<f32> },
    Eq { before: [f64; 5] },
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
    boost_db: f64,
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
    seek_dragging: bool,
    preset_popup: bool,
    right_dragging: bool,
    edit_samples: Option<Vec<f32>>,
    edit_sr: u32,
    edit_dirty: bool,
    edit_bytes: Option<std::sync::Arc<Vec<u8>>>,
    out_samples: Option<Vec<f32>>,
    out_sr: u32,
    out_dirty: bool,
    out_bytes: Option<std::sync::Arc<Vec<u8>>>,
    baked_eq: [f64; 5],
    preview_peaks: Option<Vec<f32>>,
    preview_dur: f64,
    preview_audio: Option<std::sync::Arc<Vec<u8>>>,
    preview_pos: f64,
    preview_eq: [f64; 5],
    clipboard: Vec<f32>,
    clipboard_sr: u32,
    undo_stack: Vec<EditUndo>,
    redo_stack: Vec<EditUndo>,
    zoom: f64,
    view_start: f64,
    view_dragging: bool,
    busy: bool,
    job_rx: Option<Receiver<Result<engine::EnhanceOut, String>>>,
    preview_rx: Option<Receiver<Result<engine::EnhanceOut, String>>>,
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

fn encode_wav(samples: &[f32], sr: u32) -> Vec<u8> {
    // 16-bit PCM mono WAV (düzenlenmiş tamponu oynatıcı/motora vermek için)
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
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

// --- HTML'deki SVG ikonlarının egui'de vektör çizim karşılıkları ---
#[derive(Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Play,
    Pause,
    ChevronLeft,
    ChevronRight,
    Reset,
    Close,
    Minus,
}

fn draw_icon(painter: &egui::Painter, center: Pos2, kind: IconKind, color: Color32) {
    match kind {
        IconKind::Play => {
            // HTML: <path d="M1.5 1 L10 6 L1.5 11 Z"/> (11x12 kutu)
            let pts = vec![
                center + Vec2::new(-4.0, -5.0),
                center + Vec2::new(4.5, 0.0),
                center + Vec2::new(-4.0, 5.0),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        IconKind::Pause => {
            // HTML: iki rect (1,1,3.5,10) ve (6.5,1,3.5,10)
            for dx in [-4.5f32, 1.0f32] {
                painter.rect_filled(
                    Rect::from_min_size(center + Vec2::new(dx, -5.0), Vec2::new(3.5, 10.0)),
                    CornerRadius::same(0),
                    color,
                );
            }
        }
        IconKind::ChevronLeft | IconKind::ChevronRight => {
            let s = if kind == IconKind::ChevronLeft { -1.0 } else { 1.0 };
            let a = center + Vec2::new(-3.5 * s, -6.0);
            let b = center + Vec2::new(3.5 * s, 0.0);
            let c = center + Vec2::new(-3.5 * s, 6.0);
            let st = Stroke::new(1.8, color);
            painter.line_segment([a, b], st);
            painter.line_segment([b, c], st);
        }
        IconKind::Minus => {
            painter.rect_filled(
                Rect::from_center_size(center, Vec2::new(11.0, 1.4)),
                CornerRadius::same(0),
                color,
            );
        }
        IconKind::Close => {
            let st = Stroke::new(1.4, color);
            let d = 5.0;
            painter.line_segment(
                [center + Vec2::new(-d, -d), center + Vec2::new(d, d)],
                st,
            );
            painter.line_segment(
                [center + Vec2::new(d, -d), center + Vec2::new(-d, d)],
                st,
            );
        }
        IconKind::Reset => {
            // ↺ benzeri: açık daire yayı + ok ucu
            let r = 7.0;
            let from = 0.7f32;
            let to = 5.6f32;
            let steps = 24;
            let mut pts: Vec<Pos2> = Vec::new();
            for i in 0..=steps {
                let a = from + (to - from) * (i as f32 / steps as f32);
                pts.push(center + Vec2::new(a.cos() * r, a.sin() * r));
            }
            let st = Stroke::new(1.7, color);
            for w in pts.windows(2) {
                painter.line_segment([w[0], w[1]], st);
            }
            // Ok ucu: yayın başındaki noktada teğet yönüne bakan üçgen
            let tip = pts[0];
            let tangent = Vec2::new(-from.sin(), from.cos());
            let back = center + Vec2::new(from.cos() * r, from.sin() * r) - tangent * 5.0;
            let perp = Vec2::new(-tangent.y, tangent.x);
            let tri = vec![
                tip + tangent * 1.5,
                back + perp * 3.2,
                back - perp * 3.2,
            ];
            painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
        }
    }
}

fn draw_upload_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, width: f32) {
    // HTML SVG (48 kutusu): M24 34V10 / M14 20l10-10 10 10 / tray
    let k = size / 48.0;
    let p = |x: f32, y: f32| center + Vec2::new((x - 24.0) * k, (y - 24.0) * k);
    let st = Stroke::new(width, color);
    painter.line_segment([p(24.0, 34.0), p(24.0, 10.0)], st);
    painter.line_segment([p(14.0, 20.0), p(24.0, 10.0)], st);
    painter.line_segment([p(24.0, 10.0), p(34.0, 20.0)], st);
    // Tepsi: kenarlar + yuvarlak köşeli alt
    let tray = [
        p(8.0, 34.0),
        p(8.0, 38.0),
        p(9.5, 40.5),
        p(12.0, 42.0),
        p(36.0, 42.0),
        p(38.5, 40.5),
        p(40.0, 38.0),
        p(40.0, 34.0),
    ];
    for w in tray.windows(2) {
        painter.line_segment([w[0], w[1]], st);
    }
}

fn draw_dashed_rounded_rect(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    // Yuvarlak köşeli dikdörtgenin çevresini örnekleyip kesikli çizgiyi köşelerden de geçir
    let rect = rect.shrink(0.5);
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let (l, t, rt, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let mut pts: Vec<Pos2> = Vec::new();
    let step = 2.0f32;
    let mut push_line = |pts: &mut Vec<Pos2>, from: Pos2, to: Pos2| {
        let len = from.distance(to);
        let n = (len / step).ceil().max(1.0) as usize;
        for i in 1..=n {
            let f = i as f32 / n as f32;
            pts.push(from + (to - from) * f);
        }
    };
    let mut push_arc = |pts: &mut Vec<Pos2>, center: Pos2, a0: f32, a1: f32| {
        let sweep = (a1 - a0).abs();
        let n = ((sweep.to_radians() * r) / step).ceil().max(1.0) as usize;
        for i in 1..=n {
            let a = a0 + (a1 - a0) * (i as f32 / n as f32);
            pts.push(center + Vec2::new(a.cos() * r, a.sin() * r));
        }
    };
    pts.push(Pos2::new(l + r, t));
    push_line(&mut pts, Pos2::new(l + r, t), Pos2::new(rt - r, t));
    push_arc(&mut pts, Pos2::new(rt - r, t + r), -90.0, 0.0);
    push_line(&mut pts, Pos2::new(rt, t + r), Pos2::new(rt, b - r));
    push_arc(&mut pts, Pos2::new(rt - r, b - r), 0.0, 90.0);
    push_line(&mut pts, Pos2::new(rt - r, b), Pos2::new(l + r, b));
    push_arc(&mut pts, Pos2::new(l + r, b - r), 90.0, 180.0);
    push_line(&mut pts, Pos2::new(l, b - r), Pos2::new(l, t + r));
    push_arc(&mut pts, Pos2::new(l + r, t + r), 180.0, 270.0);

    let mut in_dash = true;
    let mut left = dash;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg_len = a.distance(b);
        if seg_len < 0.01 {
            continue;
        }
        let mut done = 0.0f32;
        while done < seg_len {
            let take = left.min(seg_len - done);
            if in_dash && take > 0.01 {
                let s = a + (b - a) * (done / seg_len);
                let e = a + (b - a) * ((done + take) / seg_len);
                painter.line_segment([s, e], stroke);
            }
            done += take;
            left -= take;
            if left <= 0.01 {
                in_dash = !in_dash;
                left = if in_dash { dash } else { gap };
            }
        }
    }
}

fn icon_button(
    ui: &mut Ui,
    size: Vec2,
    radius: u8,
    fill: Color32,
    fill_hover: Color32,
    border: Stroke,
    border_hover: Stroke,
    icon: Color32,
    icon_hover: Color32,
    kind: IconKind,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(rect);
    let hov = resp.hovered();
    let bg = if hov { fill_hover } else { fill };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(radius), bg);
    }
    let bd = if hov { border_hover } else { border };
    if bd != Stroke::NONE {
        painter.rect_stroke(rect, CornerRadius::same(radius), bd, egui::StrokeKind::Inside);
    }
    draw_icon(&painter, rect.center(), kind, if hov { icon_hover } else { icon });
    resp
}

#[allow(clippy::too_many_arguments)]
fn text_button(
    ui: &mut Ui,
    size: Vec2,
    radius: u8,
    text: &str,
    fill: Color32,
    fill_hover: Color32,
    border: Color32,
    border_hover: Color32,
    text_col: Color32,
    text_hover: Color32,
    font_size: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter_at(rect);
    let hov = resp.hovered();
    painter.rect_filled(
        rect,
        CornerRadius::same(radius),
        if hov { fill_hover } else { fill },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, if hov { border_hover } else { border }),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::new(font_size, FontFamily::Proportional),
        if hov { text_hover } else { text_col },
    );
    resp
}

/// HTML .seek-bar/.vol-bar karşılığı: 6px koyu ray + 3px köşeli açık tutamak.
fn custom_slider(
    ui: &mut Ui,
    value: &mut f64,
    min: f64,
    max: f64,
    width: f32,
    thumb: f32,
    gradient: bool,
) -> (egui::Response, bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut changed = false;
    if resp.clicked() || resp.dragged() || resp.drag_started() {
        if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
            let r = ((pos.x - rect.left() - thumb / 2.0) / (width - thumb).max(1.0))
                .clamp(0.0, 1.0);
            let new = min + r as f64 * (max - min);
            if (new - *value).abs() > 1e-9 {
                *value = new;
                changed = true;
            }
        }
    }
    // Tekerlek / touchpad kaydırma: değerin üstündeyken ayarla
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.01 {
            let nv = (*value + scroll as f64 * (max - min) * 0.001).clamp(min, max);
            if (nv - *value).abs() > 1e-9 {
                *value = nv;
                changed = true;
            }
        }
    }
    let painter = ui.painter_at(rect);
    let cy = rect.center().y;
    let track = Rect::from_min_size(Pos2::new(rect.left(), cy - 3.0), Vec2::new(width, 6.0));
    if gradient {
        // #loudnormDb rayı: yeşil -> altın -> kırmızı gradyanı
        let stops: [(f32, (u8, u8, u8)); 3] = [
            (0.0, (127, 211, 166)),
            (0.55, (216, 196, 106)),
            (1.0, (224, 122, 106)),
        ];
        let seg = (width / 40.0).ceil().max(1.0);
        let mut i = 0u32;
        while (i as f32) * seg < width {
            let t = ((i as f32) * seg / width).clamp(0.0, 1.0);
            let (c1, c2, lt) = if t < 0.55 {
                (stops[0].1, stops[1].1, t / 0.55)
            } else {
                (stops[1].1, stops[2].1, (t - 0.55) / 0.45)
            };
            let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * lt).round() as u8;
            let c = Color32::from_rgb(lerp(c1.0, c2.0), lerp(c1.1, c2.1), lerp(c1.2, c2.2));
            let sx = rect.left() + (i as f32) * seg;
            let sw = (seg + 1.0).min(rect.right() - sx);
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(sx, cy - 3.0), Vec2::new(sw, 6.0)),
                CornerRadius::ZERO,
                c,
            );
            i += 1;
        }
    } else {
        painter.rect_filled(track, CornerRadius::same(3), col((13, 16, 17)));
    }
    painter.rect_stroke(
        track,
        CornerRadius::same(3),
        Stroke::new(1.0, col((42, 47, 50))),
        egui::StrokeKind::Inside,
    );
    let ratio = if max > min {
        ((*value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    } as f32;
    let tx = rect.left() + thumb / 2.0 + ratio * (width - thumb);
    let trect = Rect::from_center_size(Pos2::new(tx, cy), Vec2::new(thumb, thumb));
    painter.rect_filled(
        Rect::from_min_size(trect.min + Vec2::new(0.0, 1.5), trect.size()),
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(0, 0, 0, 110),
    );
    painter.rect_filled(trect, CornerRadius::same(3), col((142, 151, 157)));
    let hrect = Rect::from_min_max(trect.min, Pos2::new(trect.right(), trect.top() + thumb * 0.55));
    painter.rect_filled(hrect, CornerRadius::same(3), col((216, 221, 224)));
    painter.rect_stroke(
        trect,
        CornerRadius::same(3),
        Stroke::new(1.0, col((17, 17, 17))),
        egui::StrokeKind::Inside,
    );
    (resp, changed)
}

fn slider_track_rect(rect: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(rect.left() + 10.0, rect.bottom() - 29.0),
        Vec2::new(rect.width() - 20.0, 6.0),
    )
}

fn slider_hit_rect(rect: Rect) -> Rect {
    slider_track_rect(rect).expand(7.0)
}

fn time_label(ui: &mut Ui, text: &str, width: f32) -> egui::Response {
    // .player-time: mono 11px, #aeb8bd, ortalı
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::new(11.0, FontFamily::Monospace),
        Color32::from_rgb(174, 184, 189),
    );
    resp
}

impl App {
    pub fn new() -> Self {
        let lang = Lang::En; // uygulama yalnızca İngilizce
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
            boost_db: 0.0,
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
            seek_dragging: false,
            preset_popup: false,
            right_dragging: false,
            edit_samples: None,
            edit_sr: 0,
            edit_dirty: false,
            edit_bytes: None,
            out_samples: None,
            out_sr: 0,
            out_dirty: false,
            out_bytes: None,
            baked_eq: [0.0; 5],
            preview_peaks: None,
            preview_dur: 0.0,
            preview_audio: None,
            preview_pos: 0.0,
            preview_eq: [0.0; 5],
            clipboard: Vec::new(),
            clipboard_sr: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            zoom: 1.0,
            view_start: 0.0,
            view_dragging: false,
            busy: false,
            job_rx: None,
            preview_rx: None,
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
                    "Motor bulunamadı; uygulamanın tek dosya hâlinde olduğundan emin olun.",
                    "Engine not found; make sure the app is the single-file build.",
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

    fn reset_all(&mut self) {
        // İlk açılış ekranına tam sıfırlama
        self.job_rx = None;
        self.preview_rx = None;
        self.busy = false;
        self.player.stop();
        self.preset_popup = false;
        self.range_sel = None;
        self.range_anchor = None;
        self.right_dragging = false;
        self.dragging_eq = None;
        self.seeking = false;
        self.seek_dragging = false;
        self.eq = [0.0; 5];
        self.baked_eq = [0.0; 5];
        self.preview_peaks = None;
        self.preview_dur = 0.0;
        self.preview_audio = None;
        self.preview_pos = 0.0;
        self.preview_eq = [0.0; 5];
        self.player.set_eq(self.eq, true);
        self.zoom = 1.0;
        self.view_start = 0.0;
        self.loop_enabled = false;
        self.player.loop_range = false;
        self.volume = 100.0;
        self.player.set_volume(1.0);
        self.boost_db = 0.0;
        self.file_path = None;
        self.file_name.clear();
        self.file_size = 0;
        self.input_peaks.clear();
        self.input_duration = 0.0;
        self.output_path = None;
        self.output_peaks.clear();
        self.output_duration = 0.0;
        self.output_filename.clear();
        self.edit_samples = None;
        self.edit_dirty = false;
        self.edit_bytes = None;
        self.out_samples = None;
        self.out_dirty = false;
        self.out_bytes = None;
        self.clipboard.clear();
        self.clipboard_sr = 0;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.active_tab = Tab::Input;
        let idx = self
            .presets
            .iter()
            .position(|p| p.id == "df_voice_clean")
            .unwrap_or(0);
        self.apply_preset(idx);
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

    fn view_range(&self) -> (f64, f64) {
        let dur = self.active_duration();
        if dur <= 0.0 || self.zoom <= 1.0 {
            return (0.0, dur);
        }
        let vis = dur / self.zoom;
        let start = self.view_start.clamp(0.0, (dur - vis).max(0.0));
        (start, start + vis)
    }

    fn pan_view(&mut self, delta_px: f64, width_px: f32) {
        let dur = self.active_duration();
        if dur <= 0.0 || self.zoom <= 1.001 {
            return;
        }
        let vis = dur / self.zoom;
        let shift = delta_px * vis / width_px.max(1.0) as f64;
        self.view_start = (self.view_start + shift).clamp(0.0, (dur - vis).max(0.0));
    }

    fn zoom_at(&mut self, factor: f64, center_t: f64) {
        let dur = self.active_duration();
        if dur <= 0.0 {
            return;
        }
        let (vs, ve) = self.view_range();
        let frac = if ve > vs {
            ((center_t - vs) / (ve - vs)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        self.zoom = (self.zoom * factor).clamp(1.0, 64.0);
        if self.zoom <= 1.001 {
            self.zoom = 1.0;
            self.view_start = 0.0;
            return;
        }
        let vis = dur / self.zoom;
        self.view_start = (center_t - frac * vis).clamp(0.0, (dur - vis).max(0.0));
    }

    fn active_duration(&self) -> f64 {
        match self.active_tab {
            Tab::Output | Tab::Info if self.preview_peaks.is_some() => self.preview_dur,
            Tab::Output if self.output_duration > 0.0 => self.output_duration,
            _ => self.input_duration,
        }
    }

    fn load_file(&mut self, path: PathBuf) {
        self.player.stop();
        self.range_sel = None;
        self.range_anchor = None;
        self.right_dragging = false;
        self.dragging_eq = None;
        self.seeking = false;
        self.output_path = None;
        self.output_peaks.clear();
        self.output_duration = 0.0;
        self.output_filename.clear();
        self.edit_samples = None;
        self.edit_dirty = false;
        self.edit_bytes = None;
        self.out_samples = None;
        self.out_dirty = false;
        self.out_bytes = None;
        self.baked_eq = [0.0; 5];
        self.preview_peaks = None;
        self.preview_dur = 0.0;
        self.preview_audio = None;
        self.preview_pos = 0.0;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.zoom = 1.0;
        self.view_start = 0.0;

        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "audio".to_string());
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);

        match decode_waveform(&path) {
            Ok((samples, dur, sr)) => {
                self.input_peaks = compute_peaks(&samples, 3600);
                self.input_duration = dur;
                // Düzenleme tamponu (Ctrl+C/X/V): makul boyutta ise tut
                if samples.len() <= 16_000_000 {
                    self.edit_samples = Some(samples);
                    self.edit_sr = sr;
                }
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

        self.player.set_eq(self.eq, true);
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

    fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.player.pause();
            return;
        }
        let at_end = self.player.duration > 0.0
            && self.player.position >= self.player.duration - 0.05;
        let range_start = match self.range_sel {
            Some((a, b)) if b > a => Some(a),
            _ => None,
        };
        let outside_range = match self.range_sel {
            Some((a, b)) if b > a => {
                self.player.position < a || self.player.position >= b
            }
            _ => false,
        };
        if at_end {
            // Decoder tükenmiş: play() baştan yükler, sonra aralık başına al
            self.player.play();
            if outside_range {
                if let Some(a) = range_start {
                    self.player.seek(a);
                }
            }
        } else {
            if outside_range {
                if let Some(a) = range_start {
                    self.player.seek(a);
                }
            }
            self.player.play();
        }
    }

    fn apply_player_volume(&mut self) {
        // Canlı kazanç: kullanıcı sesi × boost (motor sonrası, önizlemede de geçerli)
        let g = (self.volume as f64 / 100.0) * 10f64.powf(self.boost_db / 20.0);
        self.player.set_volume(g);
    }

    fn seek_status(&mut self, t: f64) {
        self.set_status(
            format!(
                "{} {:.1}s · zoom {:.1}",
                self.t("Konum", "Position"),
                t,
                self.zoom
            ),
            StatusKind::Normal,
        );
    }

    fn push_undo(&mut self, e: EditUndo) {
        self.undo_stack.push(e);
        if self.undo_stack.len() > 20 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn snapshot_active(&mut self) {
        if let Some(cur) = self.active_samples().cloned() {
            let out = self.edit_is_output();
            self.push_undo(EditUndo::Samples {
                output: out,
                before: cur,
            });
        }
    }

    fn refresh_side(&mut self, output: bool) {
        if output {
            // Çıkış düzenlenirse önizleme geçersizleşir
            self.preview_peaks = None;
            self.preview_audio = None;
        }
        let (samples_opt, sr) = if output {
            (self.out_samples.clone(), self.out_sr)
        } else {
            (self.edit_samples.clone(), self.edit_sr)
        };
        let Some(samples) = samples_opt else {
            return;
        };
        if sr == 0 {
            return;
        }
        let peaks = compute_peaks(&samples, 3600);
        let dur = samples.len() as f64 / sr as f64;
        let bytes = encode_wav(&samples, sr);
        if output {
            self.output_peaks = peaks;
            self.output_duration = dur;
            self.out_bytes = Some(std::sync::Arc::new(bytes));
            self.out_dirty = true;
        } else {
            self.input_peaks = peaks;
            self.input_duration = dur;
            self.edit_bytes = Some(std::sync::Arc::new(bytes));
            self.edit_dirty = true;
        }
        let tab_matches = (output && self.active_tab == Tab::Output)
            || (!output && self.active_tab == Tab::Input);
        if tab_matches {
            let was_playing = self.player.is_playing();
            let pos = self.player.position;
            self.player.set_eq(self.eq, true);
            let b = if output {
                self.out_bytes.clone()
            } else {
                self.edit_bytes.clone()
            };
            if let Some(b) = b {
                if self.player.load_bytes_at(b, pos).is_ok() && was_playing {
                    self.player.play();
                }
            }
        }
    }

    fn undo(&mut self) {
        let Some(entry) = self.undo_stack.pop() else {
            return;
        };
        match entry {
            EditUndo::Samples { output, before } => {
                let old = if output {
                    self.out_samples.replace(before.clone())
                } else {
                    self.edit_samples.replace(before.clone())
                };
                if let Some(cur) = old {
                    self.redo_stack.push(EditUndo::Samples {
                        output,
                        before: cur,
                    });
                }
                self.refresh_side(output);
            }
            EditUndo::Eq { before } => {
                let cur = self.eq;
                self.eq = before;
                self.redo_stack.push(EditUndo::Eq { before: cur });
                if matches!(self.active_tab, Tab::Input | Tab::Output) {
                    self.player.set_eq(self.eq, true);
                    self.player.reload_current();
                }
            }
        }
        self.set_status(
            self.t("Geri alındı", "Undone").to_string(),
            StatusKind::Ok,
        );
    }

    fn redo(&mut self) {
        let Some(entry) = self.redo_stack.pop() else {
            return;
        };
        match entry {
            EditUndo::Samples { output, before } => {
                let old = if output {
                    self.out_samples.replace(before.clone())
                } else {
                    self.edit_samples.replace(before.clone())
                };
                if let Some(cur) = old {
                    self.undo_stack.push(EditUndo::Samples {
                        output,
                        before: cur,
                    });
                }
                self.refresh_side(output);
            }
            EditUndo::Eq { before } => {
                let cur = self.eq;
                self.eq = before;
                self.undo_stack.push(EditUndo::Eq { before: cur });
                if matches!(self.active_tab, Tab::Input | Tab::Output) {
                    self.player.set_eq(self.eq, true);
                    self.player.reload_current();
                }
            }
        }
        self.set_status(
            self.t("Yinelendi", "Redone").to_string(),
            StatusKind::Ok,
        );
    }

    fn clipboard_resampled(&self, sr: u32) -> Vec<f32> {
        if self.clipboard_sr == sr || self.clipboard_sr == 0 {
            self.clipboard.clone()
        } else {
            let ratio = self.clipboard_sr as f64 / sr as f64;
            let out_len = ((self.clipboard.len() as f64) / ratio).round() as usize;
            (0..out_len)
                .map(|k| {
                    let src_idx = ((k as f64 * ratio) as usize).min(self.clipboard.len() - 1);
                    self.clipboard[src_idx]
                })
                .collect()
        }
    }

    // --- Düzenleme kısayolları (Ctrl+C/X/V/A): seçili aralığı kopyala/kes/yapıştır ---
    fn edit_is_output(&self) -> bool {
        self.active_tab == Tab::Output
    }

    fn active_samples(&self) -> Option<&Vec<f32>> {
        if self.edit_is_output() {
            self.out_samples.as_ref()
        } else {
            self.edit_samples.as_ref()
        }
    }

    fn active_samples_mut(&mut self) -> Option<&mut Vec<f32>> {
        if self.edit_is_output() {
            self.out_samples.as_mut()
        } else {
            self.edit_samples.as_mut()
        }
    }

    fn active_sr(&self) -> u32 {
        if self.edit_is_output() {
            self.out_sr
        } else {
            self.edit_sr
        }
    }

    fn edit_range_idx(&self) -> Option<(usize, usize)> {
        let samples = self.active_samples()?;
        let sr_val = self.active_sr();
        if sr_val == 0 || samples.is_empty() {
            return None;
        }
        let sr = sr_val as f64;
        match self.range_sel {
            Some((a, b)) if b > a => {
                let i = ((a * sr) as usize).min(samples.len());
                let j = ((b * sr).ceil() as usize).min(samples.len());
                if j > i {
                    Some((i, j))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn edit_unavailable(&mut self) {
        self.set_status(
            self.t(
                "Düzenleme kullanılamıyor (dosya çok büyük olabilir)",
                "Editing unavailable (file may be too large)",
            )
            .to_string(),
            StatusKind::Err,
        );
    }

    fn copy_range(&mut self) {
        let sr = self.active_sr();
        let copied: Vec<f32> = {
            let Some(samples) = self.active_samples() else {
                self.edit_unavailable();
                return;
            };
            match self.edit_range_idx() {
                Some((i, j)) => samples[i..j].to_vec(),
                None => samples.clone(),
            }
        };
        self.clipboard = copied;
        self.clipboard_sr = sr;
        if sr > 0 {
            self.set_status(
                format!(
                    "{} ({:.1} {})",
                    self.t("Kopyalandı", "Copied"),
                    self.clipboard.len() as f64 / sr as f64,
                    self.t("sn", "s")
                ),
                StatusKind::Ok,
            );
        }
    }

    fn cut_range(&mut self) {
        if self.active_samples().is_none() {
            self.edit_unavailable();
            return;
        }
        let Some((i, j)) = self.edit_range_idx() else {
            return;
        };
        let sr = self.active_sr();
        self.snapshot_active();
        let cut: Vec<f32> = {
            let Some(samples) = self.active_samples() else {
                return;
            };
            samples[i..j].to_vec()
        };
        if let Some(samples) = self.active_samples_mut() {
            for s in &mut samples[i..j] {
                *s = 0.0;
            }
        }
        self.clipboard = cut;
        self.clipboard_sr = sr;
        self.after_edit();
        self.set_status(
            format!(
                "{} ({:.1} {})",
                self.t("Kesildi", "Cut"),
                (j - i) as f64 / sr.max(1) as f64,
                self.t("sn", "s")
            ),
            StatusKind::Ok,
        );
    }

    fn paste_clipboard(&mut self) {
        if self.active_samples().is_none() {
            self.edit_unavailable();
            return;
        }
        let sr = self.active_sr();
        if self.clipboard.is_empty() || sr == 0 {
            self.set_status(
                self.t("Pano boş — önce Ctrl+C", "Clipboard empty — Ctrl+C first")
                    .to_string(),
                StatusKind::Err,
            );
            return;
        }
        let clip = self.clipboard_resampled(sr);
        let clip_len = clip.len();
        let at = ((self.player.position * sr as f64) as usize)
            .min(self.active_samples().map_or(0, |s| s.len()));
        self.snapshot_active();
        if let Some(samples) = self.active_samples_mut() {
            samples.splice(at..at, clip);
        } else {
            return;
        }
        self.after_edit();
        self.range_sel = Some((
            at as f64 / sr as f64,
            (at + clip_len) as f64 / sr as f64,
        ));
        self.set_status(
            format!(
                "{} ({:.1} {})",
                self.t("Yapıştırıldı", "Pasted"),
                clip_len as f64 / sr as f64,
                self.t("sn", "s")
            ),
            StatusKind::Ok,
        );
    }

    fn paste_mix(&mut self) {
        // Shift+Ctrl+V: panodakini imleç konumuna karıştırarak (üst üste ekleyerek) yapıştır
        if self.active_samples().is_none() {
            self.edit_unavailable();
            return;
        }
        let sr = self.active_sr();
        if self.clipboard.is_empty() || sr == 0 {
            self.set_status(
                self.t("Pano boş — önce Ctrl+C", "Clipboard empty — Ctrl+C first")
                    .to_string(),
                StatusKind::Err,
            );
            return;
        }
        let clip = self.clipboard_resampled(sr);
        let clip_len = clip.len();
        let at = ((self.player.position * sr as f64) as usize)
            .min(self.active_samples().map_or(0, |s| s.len()));
        self.snapshot_active();
        if let Some(samples) = self.active_samples_mut() {
            let end = at + clip_len;
            if end > samples.len() {
                samples.resize(end, 0.0);
            }
            for (dst, src) in samples[at..end].iter_mut().zip(clip.iter()) {
                *dst += *src;
            }
        } else {
            return;
        }
        self.after_edit();
        self.range_sel = Some((
            at as f64 / sr as f64,
            (at + clip_len) as f64 / sr as f64,
        ));
        self.set_status(
            format!(
                "{} ({:.1} {})",
                self.t("Karıştırılarak yapıştırıldı", "Mixed paste"),
                clip_len as f64 / sr as f64,
                self.t("sn", "s")
            ),
            StatusKind::Ok,
        );
    }

    fn select_all(&mut self) {
        let sr = self.active_sr();
        if self.active_samples().is_none() {
            self.edit_unavailable();
            return;
        }
        if let Some(samples) = self.active_samples() {
            if sr > 0 && !samples.is_empty() {
                self.range_sel = Some((0.0, samples.len() as f64 / sr as f64));
                self.set_status(
                    self.t("Tümü seçildi", "All selected").to_string(),
                    StatusKind::Ok,
                );
            }
        }
    }

    fn after_edit(&mut self) {
        let is_out = self.edit_is_output();
        self.refresh_side(is_out);
    }

    fn set_tab(&mut self, tab: Tab) {
        if tab == self.active_tab {
            return;
        }
        // Önizlemeden ayrılırken konumu sakla (dönüşte aynı yerden sürsün)
        if matches!(self.active_tab, Tab::Output | Tab::Info) && self.preview_peaks.is_some() {
            self.preview_pos = self.player.position;
        }
        let was_playing = self.player.is_playing();
        let pos = self.player.position;
        self.active_tab = tab;
        // Canlı EQ önizlemesi web'deki gibi her iki sekmede de aktif
        match tab {
            Tab::Input | Tab::Output => self.player.set_eq(self.eq, true),
            Tab::Info if self.preview_audio.is_some() => self.player.set_eq(self.eq, true),
            Tab::Info => {}
        }
        // Düzenlenmiş giriş varsa bellek kopyasını yükle
        if tab == Tab::Input && self.edit_dirty {
            if let Some(bytes) = self.edit_bytes.clone() {
                if self.player.load_bytes_at(bytes, pos).is_ok() {
                    if was_playing {
                        self.player.play();
                    }
                    return;
                }
            }
        }
        // Önizleme aktifse Settings Summary'de önizleme sesi geri yüklenir
        if tab == Tab::Info && self.preview_audio.is_some() {
            if let Some(bytes) = self.preview_audio.clone() {
                if self.player.load_bytes_at(bytes, self.preview_pos).is_ok() {
                    if was_playing {
                        self.player.play();
                    }
                    return;
                }
            }
        }
        // Önizleme aktifse Clean Output'ta önizleme sesi geri yüklenir
        if tab == Tab::Output && self.preview_audio.is_some() {
            if let Some(bytes) = self.preview_audio.clone() {
                if self.player.load_bytes_at(bytes, self.preview_pos).is_ok() {
                    if was_playing {
                        self.player.play();
                    }
                    return;
                }
            }
        }
        // Düzenlenmiş çıkış varsa bellek kopyasını yükle
        if tab == Tab::Output && self.out_dirty {
            if let Some(bytes) = self.out_bytes.clone() {
                if self.player.load_bytes_at(bytes, pos).is_ok() {
                    if was_playing {
                        self.player.play();
                    }
                    return;
                }
            }
        }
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
                            Ok((samples, dur, sr)) => {
                                self.output_peaks = compute_peaks(&samples, 3600);
                                self.output_duration = dur;
                                // Çıkış düzenlemesi tamponu (girişten bağımsız)
                                if samples.len() <= 16_000_000 {
                                    self.out_samples = Some(samples);
                                    self.out_sr = sr;
                                } else {
                                    self.out_samples = None;
                                    self.out_sr = sr;
                                }
                            }
                            Err(_) => {
                                self.output_peaks.clear();
                                self.output_duration = 0.0;
                                self.out_samples = None;
                            }
                        }
                        self.out_dirty = false;
                        self.out_bytes = None;
                        self.preview_peaks = None;
                        self.preview_audio = None;
                        self.preview_dur = 0.0;
                        self.preview_pos = 0.0;
                        self.output_path = Some(path.clone());
                        self.active_tab = Tab::Output;
                        self.player.set_eq(self.eq, true);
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
                self.out_samples = None;
                self.out_dirty = false;
                self.out_bytes = None;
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

    fn enhance_params(&self, mute_a: f64, mute_b: f64) -> serde_json::Value {
        let preset = self.preset().clone();
        crate::engine::enhance_params_for(
            &preset,
            self.noise as f64,
            self.highpass as f64,
            self.voice as f64,
            &self.eq,
            mute_a,
            mute_b,
        )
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
        // Düzenleme yapıldıysa motora düzenlenmiş tampon gider, dosya değil
        let (bytes, is_edited) = if self.edit_dirty {
            if let Some(b) = &self.edit_bytes {
                ((**b).clone(), true)
            } else {
                (Vec::new(), false)
            }
        } else {
            (Vec::new(), false)
        };
        let bytes = if is_edited {
            bytes
        } else {
            match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    self.set_status(e.to_string(), StatusKind::Err);
                    return;
                }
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
        let file_name = if is_edited {
            "edited.wav".to_string()
        } else {
            self.file_name.clone()
        };
        self.baked_eq = self.eq;
        // Seçili aralık temizlikte sessize alınmaz: seçim önizleme/döngü içindir,
        // Clean Audio tüm dosyayı temizler
        let params = self.enhance_params(-1.0, -1.0);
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

    fn start_preview(&mut self) {
        if self.busy || self.preview_rx.is_some() {
            return;
        }
        self.preview_peaks = None;
        self.preview_audio = None;
        let dur = self.input_duration;
        if dur <= 0.0 {
            self.set_status(
                self.t("Önizleme için önce dosya yükleyin.", "Load a file first for preview.")
                    .to_string(),
                StatusKind::Err,
            );
            return;
        }
        // Parça: seçili aralık (en fazla 30 sn) veya çalma konumu çevresi (12 sn)
        let (seg_a, seg_b, from_range) = match self.range_sel {
            Some((a, b)) if b > a => (a, a + (b - a).min(30.0), true),
            _ => {
                let len = 12.0f64.min(dur);
                let center = self.player.position.clamp(0.0, dur);
                let start = (center - len / 2.0).clamp(0.0, (dur - len).max(0.0));
                (start, start + len, false)
            }
        };
        // Parça baytları: düzenlenen giriş tamponundan ya da dosyadan çözülüp kesilerek
        let seg_bytes: Option<Vec<u8>> = if let Some(samples) = &self.edit_samples {
            let sr = self.edit_sr.max(1) as f64;
            let i = ((seg_a * sr) as usize).min(samples.len());
            let j = ((seg_b * sr).ceil() as usize).min(samples.len());
            if j > i {
                Some(encode_wav(&samples[i..j], self.edit_sr))
            } else {
                None
            }
        } else {
            self.file_path.as_ref().and_then(|p| {
                let bytes = std::fs::read(p).ok()?;
                let (mono, sr) = engine::decode_mono(&bytes).ok()?;
                let r = sr.max(1) as f64;
                let i = ((seg_a * r) as usize).min(mono.len());
                let j = ((seg_b * r).ceil() as usize).min(mono.len());
                if j > i {
                    Some(engine::encode_wav_pcm16(&mono[i..j], sr))
                } else {
                    None
                }
            })
        };
        let Some(seg_bytes) = seg_bytes else {
            self.edit_unavailable();
            return;
        };
        let (mute_a, mute_b) = if from_range {
            (-1.0, -1.0)
        } else {
            match self.range_sel {
                Some((a, b)) if b > a => {
                    let ma = (a - seg_a).max(0.0);
                    let mb = (b - seg_a).min(seg_b - seg_a);
                    if mb > ma {
                        (ma, mb)
                    } else {
                        (-1.0, -1.0)
                    }
                }
                _ => (-1.0, -1.0),
            }
        };
        let params = self.enhance_params(mute_a, mute_b);
        self.preview_eq = self.eq;
        self.set_status(
            self.t("Önizleme işleniyor...", "Preview processing...").to_string(),
            StatusKind::Busy,
        );
        self.busy = true;
        let (tx, rx) = mpsc::channel();
        self.preview_rx = Some(rx);
        std::thread::spawn(move || {
            let result = engine::enhance_file(&params, "preview.wav", &seg_bytes);
            let _ = tx.send(result);
        });
    }

    fn poll_preview(&mut self) {
        let Some(rx) = &self.preview_rx else {
            if self.busy && self.job_rx.is_none() {
                self.busy = false;
            }
            return;
        };
        match rx.try_recv() {
            Ok(Ok(out)) => {
                self.preview_rx = None;
                self.busy = false;
                // Önizleme parçası Settings Summary sekmesinde gösterilir
                if let Ok((mono, sr)) = engine::decode_mono(&out.data) {
                    self.preview_dur = mono.len() as f64 / sr.max(1) as f64;
                    self.preview_peaks = Some(compute_peaks(&mono, 3600));
                }
                self.active_tab = Tab::Info;
                self.preview_audio = Some(std::sync::Arc::new(out.data.clone()));
                self.preview_pos = 0.0;
                self.player.set_eq(self.eq, true);
                if self.player.load_bytes(out.data).is_ok() {
                    self.player.play();
                    self.set_status(
                        self.t("Önizleme hazır", "Preview ready").to_string(),
                        StatusKind::Ok,
                    );
                }
            }
            Ok(Err(e)) => {
                self.preview_rx = None;
                self.busy = false;
                self.set_status(e, StatusKind::Err);
            }
            Err(TryRecvError::Disconnected) => {
                self.preview_rx = None;
                self.busy = false;
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    fn unique_dest(&self, dir: &Path, suggested: &str) -> PathBuf {
        let mut cand = dir.join(suggested);
        if cand.exists() {
            let stem = Path::new(suggested)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| suggested.to_string());
            let ext = Path::new(suggested)
                .extension()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default();
            let mut n = 1;
            loop {
                let name = if ext.is_empty() {
                    format!("{} ({})", stem, n)
                } else {
                    format!("{} ({}).{}", stem, n, ext)
                };
                cand = dir.join(name);
                if !cand.exists() {
                    break;
                }
                n += 1;
            }
        }
        cand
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
            // Üzerine yazma: aynı ad varsa (1), (2)... ekle
            Some(self.unique_dest(dir, &suggested))
        } else {
            self.pick_save_dialog(&suggested)
        };
        let Some(dest) = dest_opt else { return };
        // Düzenleme/EQ/boost farkı varsa kayıt anında raya işle; yoksa dosyayı kopyala
        let needs_delta = (0..5).any(|i| (self.eq[i] - self.baked_eq[i]).abs() > 0.01);
        let needs_boost = self.boost_db.abs() > 0.01;
        let rendered: Option<Vec<u8>> = if needs_delta || needs_boost {
            let base: Option<(Vec<f32>, u32)> = if self.out_dirty {
                match &self.out_samples {
                    Some(s) => Some((s.clone(), self.out_sr)),
                    None => None,
                }
            } else {
                match std::fs::read(&src) {
                    Ok(bytes) => crate::engine::decode_mono(&bytes).ok(),
                    Err(_) => None,
                }
            };
            base.and_then(|(mut samples, sr)| {
                if sr == 0 {
                    return None;
                }
                if needs_delta {
                    let deltas: [f64; 5] =
                        std::array::from_fn(|i| self.eq[i] - self.baked_eq[i]);
                    crate::engine::apply_eq_delta(&mut samples, sr, &deltas);
                }
                if needs_boost {
                    crate::engine::apply_boost(&mut samples, sr, self.boost_db);
                }
                Some(crate::engine::encode_wav_pcm16(&samples, sr))
            })
        } else {
            None
        };
        let result = if let Some(bytes) = &rendered {
            std::fs::write(&dest, bytes)
        } else if self.out_dirty {
            match &self.out_bytes {
                Some(b) => std::fs::write(&dest, &**b),
                None => std::fs::copy(&src, &dest).map(|_| ()),
            }
        } else {
            std::fs::copy(&src, &dest).map(|_| ())
        };
        match result {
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

    fn save_preview(&mut self, force_dialog: bool) {
        let Some(audio) = self.preview_audio.clone() else {
            return;
        };
        let stem = Path::new(&self.file_name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "preview".to_string());
        let suggested = format!("{}-preview.wav", stem);
        let dest_opt = if force_dialog {
            self.pick_save_dialog(&suggested)
        } else if let Some(dir) = &self.save_dir {
            Some(self.unique_dest(dir, &suggested))
        } else {
            self.pick_save_dialog(&suggested)
        };
        let Some(dest) = dest_opt else { return };
        // Sonradan değişen EQ/boost farkı önizleme sesine işlenir
        let needs_delta =
            (0..5).any(|i| (self.eq[i] - self.preview_eq[i]).abs() > 0.01);
        let needs_boost = self.boost_db.abs() > 0.01;
        let rendered: Option<Vec<u8>> = if needs_delta || needs_boost {
            crate::engine::decode_mono(&audio).ok().and_then(|(mut samples, sr)| {
                if sr == 0 {
                    return None;
                }
                if needs_delta {
                    let deltas: [f64; 5] =
                        std::array::from_fn(|i| self.eq[i] - self.preview_eq[i]);
                    crate::engine::apply_eq_delta(&mut samples, sr, &deltas);
                }
                if needs_boost {
                    crate::engine::apply_boost(&mut samples, sr, self.boost_db);
                }
                Some(crate::engine::encode_wav_pcm16(&samples, sr))
            })
        } else {
            None
        };
        let result = match &rendered {
            Some(bytes) => std::fs::write(&dest, bytes),
            None => std::fs::write(&dest, &*audio),
        };
        match result {
            Ok(_) => {
                if let Some(parent) = dest.parent() {
                    self.save_dir = Some(parent.to_path_buf());
                    save_setting("save_dir.txt", &parent.to_string_lossy());
                }
                self.set_status(
                    format!(
                        "{}: {}",
                        self.t("Önizleme kaydedildi", "Preview saved"),
                        dest.to_string_lossy()
                    ),
                    StatusKind::Ok,
                );
            }
            Err(e) => self.set_status(e.to_string(), StatusKind::Err),
        }
    }

    fn mcp_install(&mut self) {
        match crate::integrations::install_mcp() {
            Ok(m) => self.set_status(m, StatusKind::Ok),
            Err(e) => self.set_status(e, StatusKind::Err),
        }
    }

    fn mcp_remove(&mut self) {
        match crate::integrations::remove_mcp() {
            Ok(m) => self.set_status(m, StatusKind::Ok),
            Err(e) => self.set_status(e, StatusKind::Err),
        }
    }

    fn cli_install(&mut self) {
        match crate::integrations::install_cli() {
            Ok(m) => self.set_status(m, StatusKind::Ok),
            Err(e) => self.set_status(e, StatusKind::Err),
        }
    }

    fn cli_remove(&mut self) {
        match crate::integrations::remove_cli() {
            Ok(m) => self.set_status(m, StatusKind::Ok),
            Err(e) => self.set_status(e, StatusKind::Err),
        }
    }

    fn waveform(&mut self, ui: &mut Ui) {
        let width = ui.available_width().max(240.0);
        // HTML .screen: 360px sabit (1242x735 pencerede taşmaz; küçükse kırp)
        let available = ui.available_height();
        let height = if available.is_finite() && available > 40.0 {
            (available - 98.0).clamp(180.0, 360.0)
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
            let amp = rect.height() * 0.28;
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

        let (view_s, view_e) = self.view_range();
        let view_len = (view_e - view_s).max(1e-9);
        let time_at = |pos: Pos2| -> f64 {
            if duration <= 0.0 {
                return 0.0;
            }
            let ratio = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64;
            view_s + ratio * view_len
        };

        // Sağ tuş sürükleme: aralık seçimi (Shift+sürükle de çalışır)
        let (right_pressed, right_released) = ui.input(|i| {
            let mut pressed = false;
            let mut released = false;
            for e in &i.events {
                match e {
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Secondary,
                        pressed: true,
                        ..
                    } => pressed = true,
                    egui::Event::PointerButton {
                        button: egui::PointerButton::Secondary,
                        pressed: false,
                        ..
                    } => released = true,
                    _ => {}
                }
            }
            (pressed, released)
        });
        let secondary_down =
            ui.input(|i| i.pointer.button_down(egui::PointerButton::Secondary));
        if right_pressed {
            if let Some(pos) = pointer {
                if rect.contains(pos)
                    && duration > 0.0
                    && !(self.zoom > 1.001 && slider_hit_rect(rect).contains(pos))
                {
                    let t = time_at(pos);
                    self.right_dragging = true;
                    self.range_anchor = Some(t);
                    self.range_sel = Some((t, t));
                }
            }
        }
        if self.right_dragging {
            if secondary_down {
                if let Some(pos) = pointer {
                    if let Some(anchor) = self.range_anchor {
                        let t = time_at(pos);
                        self.range_sel = Some((anchor.min(t), anchor.max(t)));
                    }
                }
            }
            if right_released || !secondary_down {
                self.right_dragging = false;
                self.range_anchor = None;
            }
        }

        // Tekerlek / touchpad: dikey = zoom, yatay veya Shift+dikey = görünümü kaydır, pinch = zoom
        if response.hovered() {
            let (dy, dx, shift_down) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.y,
                    i.smooth_scroll_delta.x,
                    i.modifiers.shift,
                )
            });
            let pinch = ui.input(|i| i.zoom_delta());
            let center_t = pointer.map_or((view_s + view_e) / 2.0, |p| time_at(p));
            if pinch != 1.0 && pinch > 0.0 {
                self.zoom_at(pinch as f64, center_t);
            } else if shift_down && dy.abs() > 0.01 {
                self.pan_view(dy as f64, rect.width());
            } else if dx.abs() > 0.01 {
                self.pan_view(dx as f64, rect.width());
            } else if dy.abs() > 0.01 {
                let factor = (dy * 0.0015).exp() as f64;
                self.zoom_at(factor, center_t);
            }
        }

        if response.drag_started() {
            if let Some(pos) = pointer {
                if shift {
                    if duration > 0.0 {
                        let t = time_at(pos);
                        self.range_anchor = Some(t);
                        self.range_sel = Some((t, t));
                    }
                } else if self.right_dragging {
                    // Sağ tuşla seçim sürükleniyor: ana tuş davranışı (seek/temizleme) yapma
                } else if self.zoom > 1.001 && slider_hit_rect(rect).contains(pos) {
                    // Kaydırma çubuğu alanı: seek/EQ başlatma
                } else {
                    // Web (pointerdown): Shift'siz tıklama önce aralığı temizler,
                    // sonra EQ/seek davranışı çalışır (EQ sürüklemesinde de temizler)
                    self.range_sel = None;
                    if self.active_tab != Tab::Info {
                        let mut hit: Option<usize> = None;
                        for (i, p) in eq_points.iter().enumerate() {
                            if pos.distance(*p) <= 16.0 {
                                hit = Some(i);
                                break;
                            }
                        }
                        if let Some(idx) = hit {
                            self.dragging_eq = Some(idx);
                            self.push_undo(EditUndo::Eq { before: self.eq });
                            let mid = rect.center().y;
                            let amp = rect.height() * 0.28;
                            let g = (((mid - pos.y) / amp) * 12.0).round().clamp(-12.0, 12.0);
                            self.eq[idx] = g as f64;
                        } else if duration > 0.0 {
                            self.seeking = true;
                            let t = time_at(pos);
                            self.player.seek(t);
                            self.seek_status(t);
                        }
                    } else if duration > 0.0 {
                        self.seeking = true;
                        let t = time_at(pos);
                            self.player.seek(t);
                            self.seek_status(t);
                    }
                }
            }
        }

        if response.dragged() {
            if let Some(pos) = pointer {
                if let Some(idx) = self.dragging_eq {
                    let mid = rect.center().y;
                    let amp = rect.height() * 0.28;
                    let g = (((mid - pos.y) / amp) * 12.0).round().clamp(-12.0, 12.0);
                    self.eq[idx] = g as f64;
                } else if let Some(anchor) = self.range_anchor {
                    let t = time_at(pos);
                    self.range_sel = Some((anchor.min(t), anchor.max(t)));
                } else if self.seeking {
                    let t = time_at(pos);
                            self.player.seek(t);
                            self.seek_status(t);
                }
            }
        }

        let click_in_slider = self.zoom > 1.001
            && pointer.map_or(false, |p| slider_hit_rect(rect).contains(p));
        if response.clicked() && duration > 0.0 && self.dragging_eq.is_none() && !shift && !click_in_slider {
            if let Some(pos) = pointer {
                // Web: Shift'siz tıklama aralığı temizler (EQ noktasında da).
                // Ama bu tıklama bir Shift/sağ-tuş sürüklemesinin bırakılmasıysa aralığı koru.
                if self.range_anchor.is_none() {
                    self.range_sel = None;
                }
                let near_eq = self.active_tab != Tab::Info
                    && eq_points.iter().any(|p| pos.distance(*p) <= 16.0);
                if !near_eq {
                    let t = time_at(pos);
                            self.player.seek(t);
                            self.seek_status(t);
                }
            }
        }

        if response.drag_stopped() {
            let was_eq = self.dragging_eq.take();
            self.range_anchor = None;
            self.seeking = false;
            if was_eq.is_some() && matches!(self.active_tab, Tab::Input | Tab::Output) {
                // Canlı EQ: yeni kazançlarla aynı konumdan yeniden yükle
                self.player.set_eq(self.eq, true);
                self.player.reload_current();
            }
        }

        if self.active_tab == Tab::Info {
            self.draw_info(&painter, rect);
            self.draw_summary_preview(&painter, rect);
            if self.preview_peaks.is_none() {
                self.draw_playhead(&painter, rect);
            }
            return;
        }

        // Zaman etiketleri HTML'deki gibi ekranın alt satırında (0:00 / orta / son);
        // dikey bölmeler dekoratif ızgaradan gelir.

        let mid = rect.center().y;
        painter.line_segment(
            [Pos2::new(rect.left(), mid), Pos2::new(rect.right(), mid)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
        );

        let draw_peaks = |peaks: &[f32], color: Color32, width_px: f32| {
            if peaks.is_empty() || duration <= 0.0 {
                return;
            }
            let half = rect.height() * 0.35;
            let (vs, ve) = self.view_range();
            let vis = (ve - vs).max(1e-9);
            for (i, peak) in peaks.iter().enumerate() {
                let frac = if peaks.len() > 1 {
                    i as f64 / (peaks.len() - 1) as f64
                } else {
                    0.0
                };
                let t = frac * duration;
                if t < vs || t > ve {
                    continue;
                }
                let x = rect.left() + ((t - vs) / vis) as f32 * rect.width();
                // Boost görünümde de izle büyütür (kayda giren kazancın aynısı)
                let disp_gain = 10f64.powf(self.boost_db / 20.0) as f32;
                let h = (*peak * disp_gain).clamp(0.01, 1.0) * half;
                painter.line_segment(
                    [Pos2::new(x, mid - h), Pos2::new(x, mid + h)],
                    Stroke::new(width_px, color),
                );
            }
        };

        // Her sekme yalnız kendi sinyalini gösterir (gölge/referans dalga yok);
        // giriş ve çıkış düzenlemeleri birbirinden bağımsızdır
        match self.active_tab {
            Tab::Input => {
                draw_peaks(&self.input_peaks, Color32::from_rgb(127, 211, 166), 1.4);
            }
            Tab::Output => {
                let peaks = self.preview_peaks.as_ref().unwrap_or(&self.output_peaks);
                draw_peaks(peaks, Color32::from_rgb(127, 211, 166), 1.4);
            }
            Tab::Info => {}
        }

        if let Some((a, b)) = self.range_sel {
            if duration > 0.0 && b > a {
                let preview_full = self.active_tab == Tab::Output && self.preview_peaks.is_some();
                let (vs, ve) = self.view_range();
                let vis = (ve - vs).max(1e-9);
                let x1 = if preview_full {
                    rect.left()
                } else {
                    rect.left() + ((a - vs) / vis) as f32 * rect.width()
                };
                let x2 = if preview_full {
                    rect.right()
                } else {
                    rect.left() + ((b - vs) / vis) as f32 * rect.width()
                };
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

        // Zoom'da yatay kaydırma çubuğu: ekran içinde, rakam şeridini kapsayacak şekilde altta
        if self.zoom > 1.001 {
            let dur = self.active_duration();
            let vis = dur / self.zoom;
            let max_start = (dur - vis).max(0.0);
            let mut frac = if max_start > 0.0 {
                (self.view_start / max_start).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let down_now = ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary));
            let prim_pressed = ui.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::PointerButton {
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    })
                })
            });
            if let Some(pos) = pointer {
                let in_zone = slider_hit_rect(rect).contains(pos);
                if in_zone {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if (prim_pressed && in_zone) || (self.view_dragging && down_now) {
                    self.view_dragging = true;
                    frac = ((pos.x - slider_track_rect(rect).left() - 6.0)
                        / (slider_track_rect(rect).width() - 12.0).max(1.0))
                        .clamp(0.0, 1.0) as f64;
                    self.view_start = frac * max_start;
                }
            }
            if !down_now {
                self.view_dragging = false;
            }
            // Çiz: ray + tutamak (custom_slider ile aynı stil)
            let track = slider_track_rect(rect);
            let cy = track.center().y;
            painter.rect_filled(track, CornerRadius::same(3), col((13, 16, 17)));
            painter.rect_stroke(
                track,
                CornerRadius::same(3),
                Stroke::new(1.0, col((42, 47, 50))),
                egui::StrokeKind::Inside,
            );
            let thumb = 12.0f32;
            let tx = track.left() + thumb / 2.0 + frac as f32 * (track.width() - thumb);
            let trect = Rect::from_center_size(Pos2::new(tx, cy), Vec2::new(thumb, thumb));
            painter.rect_filled(
                Rect::from_min_size(trect.min + Vec2::new(0.0, 1.5), trect.size()),
                CornerRadius::same(3),
                Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            );
            painter.rect_filled(trect, CornerRadius::same(3), col((142, 151, 157)));
            let hrect =
                Rect::from_min_max(trect.min, Pos2::new(trect.right(), trect.top() + thumb * 0.55));
            painter.rect_filled(hrect, CornerRadius::same(3), col((216, 221, 224)));
            painter.rect_stroke(
                trect,
                CornerRadius::same(3),
                Stroke::new(1.0, col((17, 17, 17))),
                egui::StrokeKind::Inside,
            );
        } else {
            self.view_dragging = false;
        }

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

        // Çizgi ilk/son noktada biter: kenarlara düz uzantı yok
        let mut sampled: Vec<Pos2> = Vec::new();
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
        let (vs, ve) = self.view_range();
        let vis = (ve - vs).max(1e-9);
        if self.player.position < vs || self.player.position > ve {
            return;
        }
        let ratio = ((self.player.position - vs) / vis) as f32;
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
        // .screen-readout: sağ üstte değer kutusu (GÜRÜLTÜ / DİP KES / SES)
        {
            let en = self.lang == Lang::En;
            let readout = if en {
                format!(
                    "NOISE {}%\nLOW CUT {} Hz\nVOLUME {}%",
                    self.noise.round() as i64,
                    self.highpass.round() as i64,
                    self.voice.round() as i64
                )
            } else {
                format!(
                    "GÜRÜLTÜ {}%\nDİP KES {} Hz\nSES {}%",
                    self.noise.round() as i64,
                    self.highpass.round() as i64,
                    self.voice.round() as i64
                )
            };
            let font = FontId::new(11.0, FontFamily::Monospace);
            let galley =
                painter.layout_no_wrap(readout.clone(), font.clone(), Color32::from_rgb(207, 216, 220));
            let bw = galley.size().x + 16.0;
            let bh = galley.size().y + 12.0;
            let brect = Rect::from_min_size(
                Pos2::new(rect.right() - 10.0 - bw, rect.top() + 30.0),
                Vec2::new(bw, bh),
            );
            painter.rect_filled(
                brect,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(0, 0, 0, 90),
            );
            painter.rect_stroke(
                brect,
                CornerRadius::same(4),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 15)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(brect.right() - 8.0, brect.top() + 6.0),
                Align2::RIGHT_TOP,
                readout,
                font,
                Color32::from_rgb(207, 216, 220),
            );
        }
        // .screen-hz: alt satır görünür aralığın başı / ortası / sonu
        let (vs, ve) = self.view_range();
        let hz_col = Color32::from_rgb(109, 120, 126);
        let hz_font = FontId::new(10.0, FontFamily::Monospace);
        let by = rect.bottom() - 13.0;
        painter.text(
            Pos2::new(rect.left() + 10.0, by),
            Align2::LEFT_CENTER,
            fmt_time(vs),
            hz_font.clone(),
            hz_col,
        );
        painter.text(
            rect.center_bottom() + Vec2::new(0.0, -13.0),
            Align2::CENTER_CENTER,
            fmt_time((vs + ve) / 2.0),
            hz_font.clone(),
            hz_col,
        );
        painter.text(
            Pos2::new(rect.right() - 10.0, by),
            Align2::RIGHT_CENTER,
            fmt_time(ve),
            hz_font,
            hz_col,
        );
        // .range-info: sol altta koyu chip (bottom:26px)
        let text = self.range_info_text();
        let has_range = self.range_sel.is_some();
        let tcol = if has_range {
            Color32::from_rgb(240, 163, 90)
        } else {
            Color32::from_rgb(127, 138, 144)
        };
        let font = FontId::new(10.0, FontFamily::Monospace);
        let galley = painter.layout_no_wrap(text.clone(), font.clone(), tcol);
        let chip_w = galley.size().x + 16.0;
        let chip_h = 22.0;
        let chip = Rect::from_min_size(
            Pos2::new(rect.left() + 10.0, rect.bottom() - 26.0 - chip_h),
            Vec2::new(chip_w, chip_h),
        );
        painter.rect_filled(
            chip,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(0, 0, 0, 90),
        );
        painter.rect_stroke(
            chip,
            CornerRadius::same(4),
            Stroke::new(
                1.0,
                if has_range {
                    Color32::from_rgba_unmultiplied(240, 163, 90, 128)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 15)
                },
            ),
            egui::StrokeKind::Inside,
        );
        painter.text(chip.center(), Align2::CENTER_CENTER, text, font, tcol);
    }

    fn draw_empty_state(&self, painter: &egui::Painter, rect: Rect) {
        let c = rect.center();
        let icon_color = Color32::from_rgba_unmultiplied(127, 211, 166, 90);
        let cx = c.x;
        // İkon + metin ekranın üst kısmında, ortadaki çizginin üstünde
        let icon_cy = rect.top() + rect.height() * 0.16;
        draw_upload_icon(
            painter,
            Pos2::new(cx, icon_cy),
            rect.height() * 0.12,
            icon_color,
            3.0,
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
                Pos2::new(cx, rect.top() + rect.height() * (0.30 + i as f32 * 0.05)),
                Align2::CENTER_CENTER,
                *line,
                FontId::new(12.0, FontFamily::Proportional),
                Color32::from_rgb(195, 208, 199),
            );
        }
    }

    // Önizleme dalga formu: Summary metninin altında, seçili alan tam genişlik
    fn draw_summary_preview(&self, painter: &egui::Painter, rect: Rect) {
        let Some(peaks) = &self.preview_peaks else {
            return;
        };
        let duration = self.active_duration();
        if duration <= 0.0 {
            return;
        }
        let wave_top = rect.top() + 204.0;
        let wave_bottom = (rect.bottom() - 30.0).max(wave_top + 40.0);
        let wave_rect = Rect::from_min_max(
            Pos2::new(rect.left(), wave_top),
            Pos2::new(rect.right(), wave_bottom),
        );
        let en = self.lang == Lang::En;
        painter.text(
            Pos2::new(rect.left() + 10.0, wave_top - 12.0),
            Align2::LEFT_CENTER,
            if en { "PREVIEW" } else { "ÖNİZLEME" },
            FontId::new(10.0, FontFamily::Monospace),
            Color32::from_rgb(127, 138, 144),
        );
        painter.text(
            Pos2::new(rect.right() - 10.0, wave_top - 12.0),
            Align2::RIGHT_CENTER,
            if self.player.is_playing() {
                if en { "PLAYING" } else { "ÇALIYOR" }
            } else if en {
                "PAUSED"
            } else {
                "DURAKLATILDI"
            },
            FontId::new(10.0, FontFamily::Monospace),
            Color32::from_rgb(127, 138, 144),
        );
        // Seçili alan: önizleme parçasının tamamı
        if let Some((a, b)) = self.range_sel {
            if b > a {
                painter.rect_filled(
                    wave_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(240, 163, 90, 36),
                );
                let stroke =
                    Stroke::new(1.5, Color32::from_rgba_unmultiplied(240, 163, 90, 220));
                painter.line_segment(
                    [Pos2::new(wave_rect.left(), wave_top), Pos2::new(wave_rect.left(), wave_bottom)],
                    stroke,
                );
                painter.line_segment(
                    [Pos2::new(wave_rect.right(), wave_top), Pos2::new(wave_rect.right(), wave_bottom)],
                    stroke,
                );
            }
        }
        let mid = wave_rect.center().y;
        painter.line_segment(
            [Pos2::new(rect.left(), mid), Pos2::new(rect.right(), mid)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
        );
        let half = wave_rect.height() * 0.35;
        let (vs, ve) = self.view_range();
        let vis = (ve - vs).max(1e-9);
        let disp_gain = 10f64.powf(self.boost_db / 20.0) as f32;
        let peak_col = Color32::from_rgb(127, 211, 166);
        for (i, peak) in peaks.iter().enumerate() {
            let frac = if peaks.len() > 1 {
                i as f64 / (peaks.len() - 1) as f64
            } else {
                0.0
            };
            let t = frac * duration;
            if t < vs || t > ve {
                continue;
            }
            let x = rect.left() + ((t - vs) / vis) as f32 * rect.width();
            let h = (*peak * disp_gain).clamp(0.01, 1.0) * half;
            painter.line_segment(
                [Pos2::new(x, mid - h), Pos2::new(x, mid + h)],
                Stroke::new(1.4, peak_col),
            );
        }
        if self.player.position >= vs && self.player.position <= ve {
            let x = rect.left() + ((self.player.position - vs) / vis) as f32 * rect.width();
            painter.line_segment(
                [Pos2::new(x, wave_top), Pos2::new(x, wave_bottom)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(216, 196, 106, 230)),
            );
            let tx = x.clamp(rect.left() + 6.0, rect.right() - 6.0);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(tx - 6.0, wave_top),
                    Pos2::new(tx + 6.0, wave_top),
                    Pos2::new(tx, wave_top + 10.0),
                ],
                Color32::from_rgb(216, 196, 106),
                Stroke::new(1.0, Color32::from_black_alpha(120)),
            ));
        }
        let hz_col = Color32::from_rgb(109, 120, 126);
        let hz_font = FontId::new(10.0, FontFamily::Monospace);
        let by = rect.bottom() - 13.0;
        painter.text(
            Pos2::new(rect.left() + 10.0, by),
            Align2::LEFT_CENTER,
            fmt_time(vs),
            hz_font.clone(),
            hz_col,
        );
        painter.text(
            rect.center_bottom() + Vec2::new(0.0, -13.0),
            Align2::CENTER_CENTER,
            fmt_time((vs + ve) / 2.0),
            hz_font.clone(),
            hz_col,
        );
        painter.text(
            Pos2::new(rect.right() - 10.0, by),
            Align2::RIGHT_CENTER,
            fmt_time(ve),
            hz_font,
            hz_col,
        );
    }

    fn draw_info(&self, painter: &egui::Painter, rect: Rect) {
        let en = self.lang == Lang::En;
        let lines = vec![
            format!("{}: {}", if en { "ENGINE" } else { "MOTOR" }, self.engine_display()),
            format!("{}: {}%", if en { "NOISE" } else { "GÜRÜLTÜ" }, self.noise as i64),
            format!("{}: {} Hz", if en { "LOW CUT" } else { "DİP KES" }, self.highpass as i64),
            format!("{}: {}%", if en { "VOLUME" } else { "SES" }, self.voice as i64),
            format!("{}: +{:.1} dB", if en { "BOOST" } else { "BOOST" }, self.boost_db),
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
                        "Range: {} - {} ({:.1} s)",
                        fmt_mmss_tenth(a),
                        fmt_mmss_tenth(b),
                        b - a
                    )
                } else {
                    format!(
                        "Aralık: {} - {} ({:.1} sn)",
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
        self.poll_preview();
        let range_for_player = self.range_sel;
        let locked = self.seeking || self.seek_dragging || self.range_anchor.is_some();
        let loop_whole = self.loop_enabled;
        self.player.tick(range_for_player, loop_whole, locked);

        // Zoom'da çalma konumu görünür aralığın dışına çıkarsa görünümü takip et
        if self.player.is_playing() && self.zoom > 1.0 && !self.view_dragging {
            let (vs, ve) = self.view_range();
            let pos = self.player.position;
            if pos < vs || pos >= ve {
                let vis = ve - vs;
                let dur = self.active_duration();
                self.view_start = (pos - vis * 0.1).clamp(0.0, (dur - vis).max(0.0));
            }
        }

        // Pencere sabit boyutlu: büyütme durumu oluşursa anında geri al (çift tıklama dahil)
        if ctx.input(|i| i.viewport().maximized == Some(true)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        }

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

        // Düzenleme kısayolları: Ctrl+C kopyala, Ctrl+X kes (sessize al), Ctrl+V yapıştır, Ctrl+A tümünü seç
        // NOT: egui-winit Ctrl+C/X/V'yi Event::Copy/Cut/Paste'e çevirir (Key olayı gelmez); onları dinle
        let (ev_copy, ev_cut, ev_paste) = ctx.input(|i| {
            let (mut c, mut x, mut v) = (false, false, false);
            for e in &i.events {
                match e {
                    egui::Event::Copy => c = true,
                    egui::Event::Cut => x = true,
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) => v = true,
                    _ => {}
                }
            }
            (c, x, v)
        });
        // Shift+Ctrl+V: egui-winit bunu Paste olayına çevirmez (shift dışlanır), Key olayı gelir
        let shift_ctrl_v = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. }
                    if modifiers.shift && (modifiers.ctrl || modifiers.command))
            })
        });
        if shift_ctrl_v {
            self.paste_mix();
        } else if ev_copy {
            self.copy_range();
        } else if ev_cut {
            self.cut_range();
        } else if ev_paste {
            self.paste_clipboard();
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::A)) {
            self.select_all();
        }

        // Undo/redo: Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                egui::Key::Z,
            ) || i.consume_key(egui::Modifiers::CTRL, egui::Key::Y)
        }) {
            self.redo();
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Z)) {
            self.undo();
        }

        // Zoom kısayolları: Ctrl+= yakınlaş, Ctrl+- uzaklaş, Ctrl+0 sıfırla (merkez: çalma konumu)
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::CTRL, egui::Key::Plus)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::Equals)
        }) {
            let c = self.player.position;
            self.zoom_at(1.5, c);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Minus)) {
            let c = self.player.position;
            self.zoom_at(1.0 / 1.5, c);
        } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Num0)) {
            self.zoom = 1.0;
            self.view_start = 0.0;
        }

        // Space: odak hangi widget'te olursa olsun oynat/duraklat (tuşu tüket, buton da tetiklenmesin)
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
            self.toggle_play();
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
                        Vec2::new((ui.available_width() - 150.0).max(220.0), 38.0),
                        Sense::click_and_drag(),
                    );
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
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
                        // .win-btn (42x36): kapatma hover'da kırmızı, küçültme koyu
                        let close_resp = icon_button(
                            ui,
                            Vec2::new(42.0, 36.0),
                            0,
                            Color32::TRANSPARENT,
                            col((232, 17, 35)),
                            Stroke::NONE,
                            Stroke::NONE,
                            col((154, 165, 171)),
                            Color32::WHITE,
                            IconKind::Close,
                        );
                        if close_resp.clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let min_resp = icon_button(
                            ui,
                            Vec2::new(42.0, 36.0),
                            0,
                            Color32::TRANSPARENT,
                            col((44, 51, 55)),
                            Stroke::NONE,
                            Stroke::NONE,
                            col((154, 165, 171)),
                            col((238, 242, 243)),
                            IconKind::Minus,
                        );
                        if min_resp.clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                        // .icon-btn (30x30) sıfırla: ↺ yerine çizili ok ikonu
                        let reset_resp = icon_button(
                            ui,
                            Vec2::new(30.0, 30.0),
                            5,
                            col((26, 30, 32)),
                            col((26, 30, 32)),
                            Stroke::new(1.0, col((58, 64, 68))),
                            Stroke::new(1.0, col((89, 98, 102))),
                            col((170, 179, 184)),
                            Color32::WHITE,
                            IconKind::Reset,
                        );
                        if reset_resp.clicked() {
                            self.reset_all();
                        }
                    });
                });
            });

        // --- Alt bilgi şeridi (.footnote: tam genişlik, 11px) ---
        egui::Panel::bottom("footnote")
            .frame(
                egui::Frame::new()
                    .fill(col((22, 26, 28)))
                    .stroke(Stroke::new(1.0, col((51, 57, 61))))
                    .inner_margin(egui::Margin::symmetric(18, 10)),
            )
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Created by Gurkanerol · MIT Lisansı · © 2026")
                            .font(FontId::new(11.0, FontFamily::Proportional))
                            .color(Color32::from_rgb(111, 122, 128)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(
                                self.t(
                                    "Waveform'a tıkla/sürükle: dinleme konumu · Space: oynat/duraklat",
                                    "Click/drag waveform to seek · Space play/pause",
                                ),
                            )
                            .font(FontId::new(11.0, FontFamily::Proportional))
                            .color(Color32::from_rgb(111, 122, 128)),
                        );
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

                // .process-btn (kutısız, tam genişlik; busy iken :disabled renkleri)
                let clean_text = self.t("SESİ TEMİZLE", "CLEAN AUDIO");
                let (p_fill, p_fill_h, p_border, p_border_h, p_text, p_text_h) = if self.busy {
                    (
                        col((47, 90, 63)),
                        col((47, 90, 63)),
                        col((94, 165, 122)),
                        col((94, 165, 122)),
                        col((217, 255, 233)),
                        col((217, 255, 233)),
                    )
                } else {
                    (
                        col((20, 24, 26)),
                        col((29, 39, 37)),
                        col((58, 66, 70)),
                        col((94, 165, 122)),
                        col((143, 153, 158)),
                        col(C_GREEN),
                    )
                };
                let proc_resp = text_button(
                    ui,
                    Vec2::new(ui.available_width(), 46.0),
                    4,
                    clean_text,
                    p_fill,
                    p_fill_h,
                    p_border,
                    p_border_h,
                    p_text,
                    p_text_h,
                    13.0,
                );
                if proc_resp.clicked() && !self.busy {
                    self.start_enhance();
                }
                if self.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(self.t("İşleniyor...", "Processing..."));
                    });
                }

                // Preview: kısa parçayı hızlı işleyip dinletir (uzun dosyada beklemeden ayarı bul)
                {
                    let (p_fill, p_fill_h, p_border, p_border_h, p_text, p_text_h) = if self.busy {
                        (
                            col((47, 90, 63)),
                            col((47, 90, 63)),
                            col((94, 165, 122)),
                            col((94, 165, 122)),
                            col((217, 255, 233)),
                            col((217, 255, 233)),
                        )
                    } else {
                        (
                            col((26, 31, 34)),
                            col((29, 39, 37)),
                            col((74, 85, 90)),
                            col((94, 165, 122)),
                            col((213, 220, 223)),
                            col(C_GREEN),
                        )
                    };
                    let preview_resp = text_button(
                        ui,
                        Vec2::new(ui.available_width(), 38.0),
                        4,
                        self.t("Önizleme", "Preview"),
                        p_fill,
                        p_fill_h,
                        p_border,
                        p_border_h,
                        p_text,
                        p_text_h,
                        12.0,
                    );
                    if preview_resp.clicked() && !self.busy && self.preview_rx.is_none() {
                        self.start_preview();
                    }
                }

                // Önizleme hazırsa altında kaydet satırı (yalnız önizleme varken)
                if self.preview_audio.is_some() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let w = (ui.available_width() - 46.0 - 8.0).max(80.0);
                        if text_button(
                            ui,
                            Vec2::new(w, 40.0),
                            6,
                            self.t("Önizlemeyi Kaydet", "Save Preview"),
                            col((26, 31, 34)),
                            col((43, 42, 39)),
                            col((74, 85, 90)),
                            col(C_ORANGE),
                            col((213, 220, 223)),
                            col(C_ORANGE),
                            13.0,
                        )
                        .clicked()
                        {
                            self.save_preview(false);
                        }
                        if text_button(
                            ui,
                            Vec2::new(46.0, 40.0),
                            6,
                            "…",
                            col((26, 31, 34)),
                            col((43, 42, 39)),
                            col((74, 85, 90)),
                            col(C_ORANGE),
                            col((213, 220, 223)),
                            col(C_ORANGE),
                            13.0,
                        )
                        .clicked()
                        {
                            self.save_preview(true);
                        }
                    });
                }

                // .save-row (yalnız çıktı varken): Kaydet + …
                if self.output_path.is_some() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let w = (ui.available_width() - 46.0 - 8.0).max(80.0);
                        if text_button(
                            ui,
                            Vec2::new(w, 40.0),
                            6,
                            self.t("Kaydet", "Save"),
                            col((26, 31, 34)),
                            col((43, 42, 39)),
                            col((74, 85, 90)),
                            col(C_ORANGE),
                            col((213, 220, 223)),
                            col(C_ORANGE),
                            13.0,
                        )
                        .clicked()
                        {
                            self.save_output(false);
                        }
                        if text_button(
                            ui,
                            Vec2::new(46.0, 40.0),
                            6,
                            "…",
                            col((26, 31, 34)),
                            col((43, 42, 39)),
                            col((74, 85, 90)),
                            col(C_ORANGE),
                            col((213, 220, 223)),
                            col(C_ORANGE),
                            13.0,
                        )
                        .clicked()
                        {
                            self.save_output(true);
                        }
                    });
                }

                // Entegrasyonlar: MCP / CLI kur–kaldır
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(self.t("ENTEGRASYONLAR", "INTEGRATIONS"))
                        .size(11.0)
                        .color(Color32::from_rgb(127, 138, 144)),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = ((ui.available_width() - 8.0) / 2.0).max(80.0);
                    if text_button(
                        ui,
                        Vec2::new(w, 38.0),
                        6,
                        self.t("MCP Kur", "MCP Install"),
                        col((26, 31, 34)),
                        col((43, 42, 39)),
                        col((74, 85, 90)),
                        col(C_GREEN),
                        col((213, 220, 223)),
                        col(C_GREEN),
                        13.0,
                    )
                    .clicked()
                    {
                        self.mcp_install();
                    }
                    if text_button(
                        ui,
                        Vec2::new(w, 38.0),
                        6,
                        self.t("MCP Kaldır", "MCP Remove"),
                        col((26, 31, 34)),
                        col((43, 42, 39)),
                        col((74, 85, 90)),
                        col(C_ORANGE),
                        col((213, 220, 223)),
                        col(C_ORANGE),
                        13.0,
                    )
                    .clicked()
                    {
                        self.mcp_remove();
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = ((ui.available_width() - 8.0) / 2.0).max(80.0);
                    if text_button(
                        ui,
                        Vec2::new(w, 38.0),
                        6,
                        self.t("CLI Kur", "CLI Install"),
                        col((26, 31, 34)),
                        col((43, 42, 39)),
                        col((74, 85, 90)),
                        col(C_GREEN),
                        col((213, 220, 223)),
                        col(C_GREEN),
                        13.0,
                    )
                    .clicked()
                    {
                        self.cli_install();
                    }
                    if text_button(
                        ui,
                        Vec2::new(w, 38.0),
                        6,
                        self.t("CLI Kaldır", "CLI Remove"),
                        col((26, 31, 34)),
                        col((43, 42, 39)),
                        col((74, 85, 90)),
                        col(C_ORANGE),
                        col((213, 220, 223)),
                        col(C_ORANGE),
                        13.0,
                    )
                    .clicked()
                    {
                        self.cli_remove();
                    }
                });

                // .status (margin-top:auto: panelin altında) + .meter
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let meter_w = ui.available_width();
                    let (meter_rect, _) =
                        ui.allocate_exact_size(Vec2::new(meter_w, 6.0), Sense::hover());
                    let painter = ui.painter_at(meter_rect);
                    painter.rect_filled(meter_rect, CornerRadius::same(99), col((15, 18, 19)));
                    painter.rect_stroke(
                        meter_rect,
                        CornerRadius::same(99),
                        Stroke::new(1.0, col((45, 52, 56))),
                        egui::StrokeKind::Inside,
                    );
                    let fill_w = if self.busy { meter_rect.width() * 0.65 } else { 0.0 };
                    if fill_w > 0.0 {
                        let fill_rect =
                            Rect::from_min_size(meter_rect.min, Vec2::new(fill_w, meter_rect.height()));
                        painter.rect_filled(fill_rect, CornerRadius::same(99), col(C_GREEN));
                    }
                    let color = match self.status_kind {
                        StatusKind::Ok => Color32::from_rgb(142, 216, 173),
                        StatusKind::Err => Color32::from_rgb(240, 154, 141),
                        StatusKind::Busy => Color32::from_rgb(216, 196, 106),
                        StatusKind::Normal => Color32::from_rgb(170, 180, 186),
                    };
                    ui.label(egui::RichText::new(&self.status).size(12.0).color(color));
                    ui.separator();
                });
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
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                for (tab, tr, en) in [
                    (Tab::Input, "GİRİŞ SİNYALİ", "INPUT SIGNAL"),
                    (Tab::Output, "TEMİZ ÇIKIŞ", "CLEAN OUTPUT"),
                    (Tab::Info, "AYAR ÖZETİ", "SETTINGS SUMMARY"),
                ] {
                    let selected = self.active_tab == tab;
                    let fill = if selected {
                        Color32::from_rgb(32, 38, 40)
                    } else {
                        Color32::from_rgb(20, 23, 25)
                    };
                    // .tab.active.voice/noise/air: aktif sekme kendi renginde metin + %70 kenarlık
                    let txt_color = if selected {
                        match tab {
                            Tab::Input => col(C_GREEN),
                            Tab::Output => col(C_ORANGE),
                            Tab::Info => col((126, 182, 230)),
                        }
                    } else {
                        Color32::from_rgb(143, 153, 158)
                    };
                    let border_col = if selected {
                        match tab {
                            Tab::Input => Color32::from_rgba_unmultiplied(127, 211, 166, 179),
                            Tab::Output => Color32::from_rgba_unmultiplied(240, 163, 90, 179),
                            Tab::Info => Color32::from_rgba_unmultiplied(126, 182, 230, 179),
                        }
                    } else {
                        col((52, 58, 62))
                    };
                    // Sekmeler preset kutusuyla aynı yükseklikte (38px): üst/alt çizgiler hizalı
                    let label = self.t(tr, en);
                    let text_w = ui
                        .painter()
                        .layout_no_wrap(
                            label.to_string(),
                            FontId::new(11.0, FontFamily::Proportional),
                            txt_color,
                        )
                        .size()
                        .x;
                    let (fill_h, border_h, txt_h) = if selected {
                        (fill, border_col, txt_color)
                    } else {
                        (
                            Color32::from_rgb(28, 33, 36),
                            Color32::from_rgb(106, 117, 122),
                            Color32::from_rgb(220, 226, 230),
                        )
                    };
                    if text_button(
                        ui,
                        Vec2::new(text_w + 26.0, 38.0),
                        4,
                        label,
                        fill,
                        fill_h,
                        border_col,
                        border_h,
                        txt_color,
                        txt_h,
                        11.0,
                    )
                    .clicked()
                    {
                        self.set_tab(tab);
                    }
                }

                // .preset kutusu (tek çerçeve: PRESET + iç buton + ‹ › okları)
                let preset_w = ui.available_width();
                let (cont_rect, _) =
                    ui.allocate_exact_size(Vec2::new(preset_w, 38.0), Sense::hover());
                let inner_x = cont_rect.left() + 10.0 + 64.0;
                let chev = 26.0f32;
                let gap = 8.0f32;
                let inner_w =
                    (cont_rect.right() - 10.0 - 2.0 * chev - 2.0 * gap - inner_x).max(120.0);
                let cy = cont_rect.center().y;
                let btn_rect =
                    Rect::from_min_size(Pos2::new(inner_x, cy - 15.0), Vec2::new(inner_w, 30.0));
                let prev_rect = Rect::from_min_size(
                    Pos2::new(btn_rect.right() + gap, cy - 13.0),
                    Vec2::new(chev, chev),
                );
                let next_rect = Rect::from_min_size(
                    Pos2::new(prev_rect.right() + gap, cy - 13.0),
                    Vec2::new(chev, chev),
                );
                let pointer = ui.input(|i| i.pointer.interact_pos());
                let pressed = ui.input(|i| i.pointer.any_pressed());
                let hov_btn = pointer.map_or(false, |p| btn_rect.contains(p));
                let hov_prev = pointer.map_or(false, |p| prev_rect.contains(p));
                let hov_next = pointer.map_or(false, |p| next_rect.contains(p));
                if hov_btn || hov_prev || hov_next {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let current = self.preset().clone();
                {
                    let p = ui.painter_at(cont_rect);
                    p.rect_filled(cont_rect, CornerRadius::same(5), col((23, 26, 28)));
                    p.rect_stroke(
                        cont_rect,
                        CornerRadius::same(5),
                        Stroke::new(1.0, col((58, 63, 67))),
                        egui::StrokeKind::Inside,
                    );
                    p.text(
                        Pos2::new(cont_rect.left() + 10.0, cy),
                        Align2::LEFT_CENTER,
                        "PRESET",
                        FontId::new(10.0, FontFamily::Proportional),
                        Color32::from_rgb(102, 112, 117),
                    );
                    let (bd_col, name_col) = if hov_btn {
                        (
                            Color32::from_rgba_unmultiplied(127, 211, 166, 153),
                            col(C_GREEN),
                        )
                    } else {
                        (
                            Color32::from_rgba_unmultiplied(240, 163, 90, 166),
                            tier_color(current.tier),
                        )
                    };
                    p.rect_filled(btn_rect, CornerRadius::same(6), col((22, 26, 28)));
                    p.rect_stroke(
                        btn_rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0, bd_col),
                        egui::StrokeKind::Inside,
                    );
                    p.circle_filled(
                        Pos2::new(btn_rect.left() + 14.0, cy),
                        4.0,
                        tier_color(current.tier),
                    );
                    p.text(
                        Pos2::new(btn_rect.left() + 25.0, cy),
                        Align2::LEFT_CENTER,
                        self.preset_name(&current),
                        FontId::new(13.0, FontFamily::Proportional),
                        name_col,
                    );
                    // caret (▾)
                    let cxp = btn_rect.right() - 14.0;
                    p.add(egui::Shape::convex_polygon(
                        vec![
                            Pos2::new(cxp - 4.0, cy - 2.0),
                            Pos2::new(cxp + 4.0, cy - 2.0),
                            Pos2::new(cxp, cy + 3.5),
                        ],
                        Color32::from_rgb(174, 183, 188),
                        Stroke::NONE,
                    ));
                    for (r, kind, hov) in [
                        (prev_rect, IconKind::ChevronLeft, hov_prev),
                        (next_rect, IconKind::ChevronRight, hov_next),
                    ] {
                        p.rect_filled(r, CornerRadius::same(4), col((20, 24, 26)));
                        p.rect_stroke(
                            r,
                            CornerRadius::same(4),
                            Stroke::new(
                                1.0,
                                if hov {
                                    col((106, 117, 122))
                                } else {
                                    col((58, 66, 70))
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        draw_icon(
                            &p,
                            r.center(),
                            kind,
                            if hov {
                                col((220, 226, 230))
                            } else {
                                col((143, 153, 158))
                            },
                        );
                    }
                }
                if pressed {
                    if let Some(pos) = pointer {
                        if prev_rect.contains(pos) {
                            let idx =
                                (self.preset_idx + self.presets.len() - 1) % self.presets.len();
                            self.apply_preset(idx);
                            self.preset_popup = false;
                        } else if next_rect.contains(pos) {
                            let idx = (self.preset_idx + 1) % self.presets.len();
                            self.apply_preset(idx);
                            self.preset_popup = false;
                        } else if btn_rect.contains(pos) {
                            self.preset_popup = !self.preset_popup;
                        }
                    }
                }
                // .preset-popup (özel popup: lejant + öğeler)
                if self.preset_popup {
                    let mut chosen: Option<usize> = None;
                    let area_resp = egui::Area::new(egui::Id::new("preset_popup"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(Pos2::new(btn_rect.left(), cont_rect.bottom() + 6.0))
                        .show(ui.ctx(), |ui| {
                            ui.set_width(inner_w);
                            egui::Frame::new()
                                .fill(col((26, 31, 34)))
                                .stroke(Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(240, 163, 90, 166),
                                ))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(4))
                                .show(ui, |ui| {
                                    ui.set_width(inner_w - 8.0);
                                    // .tier-legend
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 14.0;
                                        for (label, tier) in [
                                            (self.t("HAFİF", "LIGHT"), Tier::Light),
                                            (self.t("ORTA", "MEDIUM"), Tier::Medium),
                                            (self.t("TAM", "FULL"), Tier::Full),
                                        ] {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                let (dot_rect, _) = ui.allocate_exact_size(
                                                    Vec2::new(8.0, 14.0),
                                                    Sense::hover(),
                                                );
                                                ui.painter_at(dot_rect).circle_filled(
                                                    dot_rect.center(),
                                                    3.5,
                                                    tier_color(tier),
                                                );
                                                ui.label(
                                                    egui::RichText::new(label)
                                                        .font(FontId::new(
                                                            10.0,
                                                            FontFamily::Proportional,
                                                        ))
                                                        .color(Color32::from_rgb(
                                                            138, 148, 155,
                                                        )),
                                                );
                                            });
                                        }
                                    });
                                    ui.separator();
                                    for (i, pr) in self.presets.iter().enumerate() {
                                        let is_sel = i == self.preset_idx;
                                        let (row_rect, row_resp) = ui.allocate_exact_size(
                                            Vec2::new(inner_w - 8.0, 32.0),
                                            Sense::click(),
                                        );
                                        let p2 = ui.painter_at(row_rect);
                                        if is_sel {
                                            p2.rect_filled(
                                                row_rect,
                                                CornerRadius::same(4),
                                                Color32::from_rgba_unmultiplied(
                                                    240, 163, 90, 31,
                                                ),
                                            );
                                        }
                                        let hov = row_resp.hovered();
                                        let name_col = if is_sel {
                                            col(C_ORANGE)
                                        } else if hov {
                                            col(C_GREEN)
                                        } else {
                                            Color32::from_rgb(201, 211, 216)
                                        };
                                        p2.circle_filled(
                                            Pos2::new(row_rect.left() + 14.0, row_rect.center().y),
                                            4.0,
                                            tier_color(pr.tier),
                                        );
                                        p2.text(
                                            Pos2::new(row_rect.left() + 25.0, row_rect.center().y),
                                            Align2::LEFT_CENTER,
                                            self.preset_name(pr),
                                            FontId::new(12.0, FontFamily::Proportional),
                                            name_col,
                                        );
                                        let engine_label = match pr.engine {
                                            "resemble" => "Resemble",
                                            "dpdfnet" => "DPDFNet",
                                            _ => "DeepFilterNet",
                                        };
                                        p2.text(
                                            Pos2::new(row_rect.right() - 12.0, row_rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            engine_label,
                                            FontId::new(10.0, FontFamily::Proportional),
                                            Color32::from_rgb(127, 138, 144),
                                        );
                                        if row_resp.clicked() {
                                            chosen = Some(i);
                                        }
                                    }
                                });
                        });
                    if let Some(i) = chosen {
                        self.apply_preset(i);
                        self.preset_popup = false;
                    } else if pressed {
                        if let Some(pos) = pointer {
                            if !btn_rect.contains(pos) && !area_resp.response.rect.contains(pos) {
                                self.preset_popup = false;
                            }
                        }
                    }
                }
            });

            ui.add_space(12.0); // .display-top margin-bottom
            ui.horizontal(|ui| {
                let avail = ui.available_width();
                // .transport: dropzone esnek büyür, norm-stack 300px (sağ kenar hizalı)
                let stack_w = 300.0f32;
                let dz_w = (avail - stack_w - 8.0).max(260.0);
                let title = self.t("Ses dosyasını sürükleyip bırakın veya tıklayın", "Drag & drop an audio file or click");
                let sub = if self.file_name.is_empty() {
                    self.t("Dosya seçilmedi", "No file selected").to_string()
                } else {
                    self.file_name.clone()
                };
                // .dropzone: kesikli çerçeve + ikon kutusu + sol hizalı metin
                let (dz_rect, dz_resp) =
                    ui.allocate_exact_size(Vec2::new(dz_w, 72.0), Sense::click());
                let dz_resp = dz_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let dragging_file = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
                {
                    let p = ui.painter_at(dz_rect);
                    let hov = dz_resp.hovered() || dragging_file;
                    let fill = if dragging_file {
                        col((34, 38, 31))
                    } else if dz_resp.hovered() {
                        col((26, 36, 30))
                    } else {
                        col((23, 27, 29))
                    };
                    p.rect_filled(dz_rect, CornerRadius::same(8), fill);
                    let dash_col = if hov {
                        col(C_GREEN_DARK)
                    } else {
                        col((74, 85, 90))
                    };
                    // Düz çerçeve, doğrudan radüslü (köşe taşması yok)
                    p.rect_stroke(
                        dz_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0, dash_col),
                        egui::StrokeKind::Inside,
                    );
                    if dragging_file {
                        p.rect_stroke(
                            dz_rect.shrink(2.0),
                            CornerRadius::same(6),
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(216, 196, 106, 80)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    // İkon kutusu (.dropzone-icon 38x38)
                    let icon_rect = Rect::from_center_size(
                        Pos2::new(dz_rect.left() + 16.0 + 19.0, dz_rect.center().y),
                        Vec2::new(38.0, 38.0),
                    );
                    p.rect_filled(icon_rect, CornerRadius::same(8), col((16, 19, 20)));
                    p.rect_stroke(
                        icon_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0, if hov { col(C_GREEN_DARK) } else { col((52, 60, 64)) }),
                        egui::StrokeKind::Inside,
                    );
                    let icon_col = if hov {
                        col(C_GREEN)
                    } else {
                        col(C_ACCENT)
                    };
                    draw_upload_icon(&p, icon_rect.center(), 22.0, icon_col, 2.0);
                    // Metinler (sol hizalı)
                    let tx = icon_rect.right() + 14.0;
                    p.text(
                        Pos2::new(tx, dz_rect.center().y - 11.0),
                        Align2::LEFT_CENTER,
                        title,
                        FontId::new(13.0, FontFamily::Proportional),
                        Color32::from_rgb(230, 234, 236),
                    );
                    p.text(
                        Pos2::new(tx, dz_rect.center().y + 10.0),
                        Align2::LEFT_CENTER,
                        sub.clone(),
                        FontId::new(11.0, FontFamily::Proportional),
                        Color32::from_rgb(138, 148, 155),
                    );
                }
                if dz_resp.clicked() {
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
                    ui.set_width(stack_w);
                    // .display-meta (sağ hizalı mono küçük, sabit 16px satır) + .upload-options
                    let meta = if self.file_name.is_empty() {
                        self.t("Henüz dosya seçilmedi", "No file selected yet").to_string()
                    } else {
                        self.file_name.clone()
                    };
                    let (meta_rect, _) =
                        ui.allocate_exact_size(Vec2::new(stack_w, 16.0), Sense::hover());
                    ui.painter_at(meta_rect).text(
                        Pos2::new(meta_rect.right(), meta_rect.center().y),
                        Align2::RIGHT_CENTER,
                        meta,
                        FontId::new(11.0, FontFamily::Monospace),
                        Color32::from_rgb(138, 148, 155),
                    );
                    ui.add_space(6.0);
                    // .upload-options kutusu
                    egui::Frame::new()
                        .fill(col((25, 29, 31)))
                        .stroke(Stroke::new(1.0, col((47, 54, 57))))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            ui.set_width(stack_w - 28.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 16.0;
                                ui.label(
                                    egui::RichText::new("+")
                                        .font(FontId::new(14.0, FontFamily::Proportional))
                                        .strong()
                                        .color(Color32::from_rgb(127, 211, 166)),
                                );
                                let (_r, changed) = custom_slider(ui, &mut self.boost_db, -10.0, 18.0, 110.0, 12.0, true);
                                if changed {
                                    self.boost_db = (self.boost_db * 2.0).round() / 2.0;
                                    self.apply_player_volume();
                                }
                                time_label(ui, &format!("{:+.1} dB", self.boost_db), 56.0);
                            });
                        });
                });
            });

            ui.add_space(14.0); // .transport margin-bottom
            self.waveform(ui);

            ui.add_space(12.0);
            // .player-bar: gradyanlı koyu panel, 8px köşe, 10/14 iç boşluk
            egui::Frame::new()
                .fill(col((24, 28, 30)))
                .stroke(Stroke::new(1.0, col((47, 54, 57))))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.horizontal(|ui| {
                let avail0 = ui.available_width();
                let ses_w = if self.lang == Lang::En { 54.0 } else { 28.0 };
                let seek_w = (avail0 - (52.0 + 38.0 + 38.0 + 96.0 + 62.0 + ses_w) - 12.0 * 6.0)
                    .clamp(120.0, 720.0);
                let playing = self.player.is_playing();
                let play_kind = if playing { IconKind::Pause } else { IconKind::Play };
                if icon_button(
                    ui,
                    Vec2::new(52.0, 31.0),
                    4,
                    col((20, 24, 26)),
                    col((23, 33, 29)),
                    Stroke::new(1.0, col((58, 66, 70))),
                    Stroke::new(1.0, col((94, 165, 122))),
                    col((143, 153, 158)),
                    col(C_GREEN),
                    play_kind,
                )
                .clicked()
                {
                    self.toggle_play();
                }
                time_label(ui, &fmt_time(self.player.position), 38.0);
                let mut pos = self.player.position;
                let dur = self.active_duration().max(0.0);
                let (seek_resp, seek_changed) =
                    custom_slider(ui, &mut pos, 0.0, dur.max(0.001), seek_w, 14.0, false);
                self.seek_dragging = seek_resp.dragged();
                if seek_changed {
                    self.player.seek(pos);
                }
                time_label(ui, &fmt_time(dur), 38.0);
                ui.label(
                    egui::RichText::new(self.t("SES", "VOLUME"))
                        .font(FontId::new(10.0, FontFamily::Proportional))
                        .color(Color32::from_rgb(138, 148, 155)),
                );
                let mut vol = self.volume as f64;
                let (_vol_resp, vol_changed) = custom_slider(ui, &mut vol, 0.0, 100.0, 96.0, 12.0, false);
                if vol_changed {
                    self.volume = vol as f32;
                    self.apply_player_volume();
                }
                // .sbtn.loop-btn / .active-s
                let loop_active = self.loop_enabled;
                let (loop_rect, loop_resp) =
                    ui.allocate_exact_size(Vec2::new(62.0, 31.0), Sense::click());
                let loop_resp = loop_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                {
                    let p = ui.painter_at(loop_rect);
                    let hov = loop_resp.hovered();
                    let (fill, border, text_col) = if loop_active {
                        (col((47, 90, 63)), col((94, 165, 122)), col((217, 255, 233)))
                    } else if hov {
                        (col((20, 24, 26)), col((106, 117, 122)), col((220, 226, 230)))
                    } else {
                        (col((20, 24, 26)), col((58, 66, 70)), col((143, 153, 158)))
                    };
                    p.rect_filled(loop_rect, CornerRadius::same(4), fill);
                    p.rect_stroke(
                        loop_rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0, border),
                        egui::StrokeKind::Inside,
                    );
                    p.text(
                        loop_rect.center(),
                        Align2::CENTER_CENTER,
                        "Loop",
                        FontId::new(11.0, FontFamily::Proportional),
                        text_col,
                    );
                }
                if loop_resp.clicked() {
                    self.loop_enabled = !self.loop_enabled;
                    self.player.loop_range = self.loop_enabled;
                }
            });
                });

            // .curve-legend: altında renk lejantı
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let legend: Vec<(Color32, &str)> = vec![
                    (col(C_GREEN), self.t("Giriş / orijinal", "Input / original")),
                    (col(C_ORANGE), self.t("Temizlenmiş çıkış", "Cleaned output")),
                    (col((126, 182, 230)), self.t("Filtre sınırı", "Filter boundary")),
                    (
                        col((127, 136, 141)),
                        self.t("Yerel işlem (dosya yüklenmez)", "Local processing (file never uploaded)"),
                    ),
                ];
                for (c, label) in legend {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(14.0, 10.0), Sense::hover());
                        let p = ui.painter_at(rect);
                        p.rect_filled(
                            Rect::from_center_size(rect.center(), Vec2::new(14.0, 3.0)),
                            CornerRadius::same(2),
                            c,
                        );
                        ui.label(
                            egui::RichText::new(label)
                                .font(FontId::new(11.0, FontFamily::Proportional))
                                .color(Color32::from_rgb(138, 148, 155)),
                        );
                    });
                }
            });
        });
    }
}




