use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

pub const EQ_FREQS: [f64; 5] = [60.0, 250.0, 1000.0, 4000.0, 12000.0];

pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

fn root_candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Ok(r) = std::env::var("DIALOGUE_CLEAN_ROOT") {
        if !r.trim().is_empty() {
            v.push(PathBuf::from(r));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // Paketli kurulum: exe/ yanındaki kaynaklar
            v.push(dir.to_path_buf());
            v.push(dir.join("resources"));
            // target/release/deep-filter.exe: bir üstte dialogue-clean kökü
            if let Some(parent) = dir.parent() {
                if let Some(grand) = parent.parent() {
                    v.push(grand.to_path_buf());
                }
            }
        }
    }
    v.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    if let Ok(cwd) = std::env::current_dir() {
        v.push(cwd);
    }
    v
}

pub fn find_file(rel: &str) -> Option<PathBuf> {
    for root in root_candidates() {
        let p = root.join(rel);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn find_in_path(prog: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(target_os = "windows") {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string())
            .split(';')
            .map(|s| s.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    };
    let names: Vec<String> = if cfg!(target_os = "windows") && !prog.ends_with(".exe") {
        exts.iter().map(|e| format!("{}{}", prog, e)).collect()
    } else {
        vec![prog.to_string()]
    };
    for dir in std::env::split_paths(&path_var) {
        for n in &names {
            let p = dir.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

// ffmpeg yok: decode/filtre/loudnorm Rust içinde yapılır (tek exe).

fn python_candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("PYTHON") {
        if !p.trim().is_empty() {
            v.push(PathBuf::from(p));
        }
    }
    if let Ok(up) = std::env::var("USERPROFILE") {
        v.push(PathBuf::from(&up).join(r"AppData\Local\Programs\Python\Python312\python.exe"));
    }
    v.push(PathBuf::from(r"C:\Python312\python.exe"));
    v
}

fn python_cmd() -> Option<(String, Vec<String>)> {
    for p in python_candidates() {
        if p.exists() {
            return Some((p.to_string_lossy().to_string(), vec![]));
        }
    }
    if let Some(p) = find_in_path(if cfg!(target_os = "windows") { "python.exe" } else { "python3" }) {
        return Some((p.to_string_lossy().to_string(), vec![]));
    }
    if cfg!(target_os = "windows") {
        if let Some(p) = find_in_path("py.exe") {
            return Some((p.to_string_lossy().to_string(), vec!["-3.12".to_string()]));
        }
    }
    None
}

pub fn df_bin() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("DF_BIN") {
        if !v.trim().is_empty() {
            return Some(PathBuf::from(v));
        }
    }
    let plat = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let name = match (plat, arch) {
        ("windows", _) => "deep-filter.exe",
        ("macos", "aarch64") => "deep-filter-macos-arm64",
        ("macos", _) => "deep-filter-macos-x64",
        ("linux", "aarch64") => "deep-filter-linux-arm64",
        (_, "aarch64") => "deep-filter-linux-arm64",
        _ => "deep-filter-linux-x64",
    };
    if let Some(p) = find_file(&format!("bin/{}", name)) {
        return Some(p);
    }
    // Bundled sidecar copy sitting next to the app executable.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join(if cfg!(target_os = "windows") { "deep-filter.exe" } else { "deep-filter" });
            if p.exists() {
                return Some(p);
            }
        }
    }
    find_file("bin/deep-filter.exe")
}

fn run_cmd(prog: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(prog);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: konsol penceresi görünmesin
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("{} çalıştırılamadı: {}", prog, e))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    if text.len() > 16000 {
        text = text[text.len() - 16000..].to_string();
    }
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!(
            "{} çıkış kodu {:?}\n{}",
            Path::new(prog).file_name().unwrap_or_default().to_string_lossy(),
            out.status.code(),
            text
        ))
    }
}

fn get_f64(params: &Value, key: &str, def: f64) -> f64 {
    match params.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(def),
        Some(Value::String(s)) => s.parse::<f64>().unwrap_or(def),
        _ => def,
    }
}

fn get_string(params: &Value, key: &str, def: &str) -> String {
    match params.get(key) {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => def.to_string(),
    }
}

fn get_bool(params: &Value, key: &str) -> bool {
    match params.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

#[cfg(target_os = "windows")]
static DF_BYTES: &[u8] = include_bytes!("../bin/deep-filter.exe");
#[cfg(target_os = "macos")]
static DF_BYTES: &[u8] = include_bytes!("../bin/deep-filter-macos-arm64");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
static DF_BYTES: &[u8] = include_bytes!("../bin/deep-filter-linux-x64");

fn df_bin_embedded() -> Result<PathBuf, String> {
    if let Some(p) = df_bin() {
        return Ok(p);
    }
    let dir = std::env::temp_dir().join("dialogue-clean");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = if cfg!(target_os = "windows") {
        "deep-filter.exe"
    } else {
        "deep-filter"
    };
    let dest = dir.join(name);
    let stale =
        std::fs::metadata(&dest).map_or(true, |m| m.len() != DF_BYTES.len() as u64);
    if stale {
        std::fs::write(&dest, DF_BYTES).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                &dest,
                std::fs::Permissions::from_mode(0o755),
            );
        }
    }
    Ok(dest)
}

const RESEMBLE_PY: &str = include_str!("../denoise_resemble.py");
const DPDFNET_PY: &str = include_str!("../denoise_dpdfnet.py");
const VENDOR_FILES: [(&str, &str); 5] = [
    (
        "vendor/deepspeed/__init__.py",
        include_str!("../vendor/deepspeed/__init__.py"),
    ),
    (
        "vendor/deepspeed/accelerator.py",
        include_str!("../vendor/deepspeed/accelerator.py"),
    ),
    (
        "vendor/deepspeed/runtime/__init__.py",
        include_str!("../vendor/deepspeed/runtime/__init__.py"),
    ),
    (
        "vendor/deepspeed/runtime/engine.py",
        include_str!("../vendor/deepspeed/runtime/engine.py"),
    ),
    (
        "vendor/deepspeed/runtime/utils.py",
        include_str!("../vendor/deepspeed/runtime/utils.py"),
    ),
];

fn py_script(name: &str, contents: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("dialogue-clean").join("py");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (rel, data) in VENDOR_FILES {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, data).map_err(|e| e.to_string())?;
    }
    let dest = dir.join(name);
    std::fs::write(&dest, contents).map_err(|e| e.to_string())?;
    Ok(dest)
}

fn decode_to_mono(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    use rodio::{Decoder, Source};
    let reader = std::io::Cursor::new(bytes.to_vec());
    let decoder = Decoder::new(reader).map_err(|e| format!("ses çözülemedi: {}", e))?;
    let sr = decoder.sample_rate().get();
    let ch = decoder.channels().get().max(1) as usize;
    let mut mono = Vec::new();
    let mut sum = 0.0f32;
    let mut n = 0usize;
    for s in decoder {
        sum += s;
        n += 1;
        if n == ch {
            mono.push(sum / ch as f32);
            sum = 0.0;
            n = 0;
        }
    }
    Ok((mono, sr))
}

fn resample_to(samples: &[f32], in_sr: u32, out_sr: u32) -> Vec<f32> {
    if in_sr == out_sr || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = out_sr as f64 / in_sr as f64;
    let out_len = (samples.len() as f64 * ratio).round() as usize;
    let cutoff = ratio.min(1.0);
    let half = 16i64;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let center = i as f64 / ratio;
        let base = center.floor() as i64;
        let mut acc = 0.0f64;
        let mut wsum = 0.0f64;
        for k in -half..=half {
            let idx = base + k;
            if idx < 0 || idx as usize >= samples.len() {
                continue;
            }
            let d = (idx as f64 - center) * cutoff;
            let sinc = if d.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
            };
            let win = 0.5 + 0.5 * (std::f64::consts::PI * (d / half as f64)).cos();
            let w = sinc * win;
            acc += samples[idx as usize] as f64 * w;
            wsum += w;
        }
        out.push(if wsum.abs() > 1e-12 {
            (acc / wsum) as f32
        } else {
            0.0
        });
    }
    out
}

fn decode_to_mono48k(bytes: &[u8]) -> Result<Vec<f32>, String> {
    let (mono, sr) = decode_to_mono(bytes)?;
    Ok(resample_to(&mono, sr, 48000))
}

fn decode_wav_file_mono48(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    decode_to_mono48k(&bytes)
}

pub fn encode_wav_pcm16(samples: &[f32], sr: u32) -> Vec<u8> {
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

struct Bq {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

fn bq_new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Bq {
    Bq {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
        x1: 0.0,
        x2: 0.0,
        y1: 0.0,
        y2: 0.0,
    }
}

fn peaking_bq(freq: f64, gain_db: f64, q: f64, sr: f64) -> Bq {
    let a = 10f64.powf(gain_db / 40.0);
    let w0 = 2.0 * std::f64::consts::PI * freq / sr;
    let alpha = w0.sin() / (2.0 * q);
    bq_new(
        1.0 + alpha * a,
        -2.0 * w0.cos(),
        1.0 - alpha * a,
        1.0 + alpha / a,
        -2.0 * w0.cos(),
        1.0 - alpha / a,
    )
}

fn highpass_bq(freq: f64, sr: f64) -> Bq {
    let w0 = 2.0 * std::f64::consts::PI * freq / sr;
    let alpha = w0.sin() / (2.0 * 0.7071);
    let c = w0.cos();
    bq_new(
        (1.0 + c) / 2.0,
        -(1.0 + c),
        (1.0 + c) / 2.0,
        1.0 + alpha,
        -2.0 * c,
        1.0 - alpha,
    )
}

fn lowpass_bq(freq: f64, sr: f64) -> Bq {
    let w0 = 2.0 * std::f64::consts::PI * freq / sr;
    let alpha = w0.sin() / (2.0 * 0.7071);
    let c = w0.cos();
    bq_new(
        (1.0 - c) / 2.0,
        1.0 - c,
        (1.0 - c) / 2.0,
        1.0 + alpha,
        -2.0 * c,
        1.0 - alpha,
    )
}

fn apply_bq(buf: &mut [f32], mut b: Bq) {
    for s in buf.iter_mut() {
        let x = *s as f64;
        let y = b.b0 * x + b.b1 * b.x1 + b.b2 * b.x2 - b.a1 * b.y1 - b.a2 * b.y2;
        b.x2 = b.x1;
        b.x1 = x;
        b.y2 = b.y1;
        b.y1 = y;
        *s = y as f32;
    }
}

fn apply_gate(buf: &mut [f32], sr: u32, thr_db: f64, ratio: f64) {
    let a_atk = (-1.0f64 / (0.005 * sr as f64)).exp();
    let a_rel = (-1.0f64 / (0.150 * sr as f64)).exp();
    let mut env = 0.0f64;
    for s in buf.iter_mut() {
        let lev = (*s as f64).abs();
        let a = if lev > env { a_atk } else { a_rel };
        env += (1.0 - a) * (lev - env);
        let env_db = 20.0 * env.max(1e-12).log10();
        let gain_db = if env_db < thr_db {
            (env_db - thr_db) * (1.0 - 1.0 / ratio)
        } else {
            0.0
        };
        *s = (*s as f64 * 10f64.powf(gain_db / 20.0)) as f32;
    }
}

fn limit_peaks(buf: &mut [f32], sr: u32, ceiling: f64) {
    // Yalnızca aşan tepeleri yumuşakça kısar; kalan aşımı clip ile garanti altına alır
    let a_atk = (-1.0f64 / (0.001 * sr as f64)).exp();
    let a_rel = (-1.0f64 / (0.100 * sr as f64)).exp();
    let mut g = 1.0f64;
    for s in buf.iter_mut() {
        let x = *s as f64;
        let target = if x.abs() > ceiling { ceiling / x.abs() } else { 1.0 };
        let a = if target < g { a_atk } else { a_rel };
        g += (1.0 - a) * (target - g);
        *s = (x * g) as f32;
    }
    let lim = ceiling as f32;
    for s in buf.iter_mut() {
        *s = s.clamp(-lim, lim);
    }
}

fn apply_loudnorm(buf: &mut [f32], sr: u32, target_i: f64) {
    // BS.1770 benzeri: K-ağırlıklı ölçüm (400ms blok, -70/+göreli kapı) + kazanç + tepe sınırı
    let mut k: Vec<f32> = buf.to_vec();
    apply_bq(&mut k, peaking_bq(1681.0, 4.0, 0.9, sr as f64));
    let block = (sr as usize * 400 / 1000).max(1);
    let hop = (sr as usize * 100 / 1000).max(1);
    let mut energies: Vec<f64> = Vec::new();
    if k.len() >= block {
        let mut start = 0usize;
        while start + block <= k.len() {
            let seg = &k[start..start + block];
            let ms: f64 =
                seg.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / block as f64;
            energies.push(ms);
            start += hop;
        }
    }
    if energies.is_empty() {
        return;
    }
    let mean = |es: &[f64]| es.iter().sum::<f64>() / es.len().max(1) as f64;
    let ungated = -0.691 + 10.0 * mean(&energies).max(1e-12).log10();
    let rel_thr = (ungated - 10.0).max(-70.0);
    let gated: Vec<f64> = energies
        .iter()
        .copied()
        .filter(|e| -0.691 + 10.0 * e.max(1e-12).log10() > rel_thr)
        .collect();
    let integrated = if gated.is_empty() {
        ungated
    } else {
        -0.691 + 10.0 * mean(&gated).max(1e-12).log10()
    };
    let gain_db = target_i - integrated;
    let gain = 10f64.powf(gain_db / 20.0);
    for s in buf.iter_mut() {
        *s = (*s as f64 * gain) as f32;
    }
    // True-peak sınırı (-1.5 dBTP)
    limit_peaks(buf, sr, 10f64.powf(-1.5 / 20.0));
}

fn safe_name(name: &str) -> String {
    Path::new(name)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

struct PostOpts {
    highpass: f64,
    lowpass: f64,
    normalize: bool,
    loudnorm_i: f64,
    eq_gains: String,
    mute_a: f64,
    mute_b: f64,
    gate_db: f64,
    gate_ratio: f64,
    mix: f64,
    output_gain: f64,
}

const SR48: u32 = 48000;

pub fn decode_mono(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    decode_to_mono(bytes)
}

pub fn apply_eq_delta(samples: &mut [f32], sr: u32, deltas: &[f64; 5]) {
    // Pişmiş EQ ile güncel EQ arasındaki farkı uygula (kaydederken)
    for i in 0..5 {
        let d = clamp(deltas[i], -24.0, 24.0);
        if d.abs() > 0.01 {
            apply_bq(samples, peaking_bq(EQ_FREQS[i], d, 1.414, sr as f64));
        }
    }
    limit_peaks(samples, sr, 10f64.powf(-1.5 / 20.0));
}

pub fn apply_boost(samples: &mut [f32], sr: u32, gain_db: f64) {
    if gain_db.abs() < 0.01 {
        return;
    }
    let g = 10f64.powf(gain_db / 20.0) as f32;
    for s in samples.iter_mut() {
        *s *= g;
    }
    limit_peaks(samples, sr, 10f64.powf(-1.5 / 20.0));
}

fn post_process_rust(wet_path: &Path, dry48: &[f32], o: &PostOpts) -> Result<Vec<f32>, String> {
    let wet = decode_wav_file_mono48(wet_path)?;
    let m = clamp(o.mix, 0.0, 1.0);
    let mut buf: Vec<f32> = if m < 0.999 {
        // ffmpeg amix karşılığı: dry*(1-m) + wet*m, süre = dry süresi
        let n = dry48.len();
        let mut out = vec![0.0f32; n];
        let mf = m as f32;
        for i in 0..n {
            let w = wet.get(i).copied().unwrap_or(0.0);
            out[i] = dry48[i] * (1.0 - mf) + w * mf;
        }
        out
    } else {
        wet
    };
    if o.highpass > 0.0 {
        apply_bq(&mut buf, highpass_bq(o.highpass, SR48 as f64));
    }
    if o.lowpass > 0.0 {
        apply_bq(&mut buf, lowpass_bq(o.lowpass, SR48 as f64));
    }
    for (i, part) in o.eq_gains.split(',').enumerate() {
        if i >= EQ_FREQS.len() {
            break;
        }
        let v = clamp(part.trim().parse::<f64>().unwrap_or(0.0), -12.0, 12.0);
        if v.abs() > 0.01 {
            apply_bq(
                &mut buf,
                peaking_bq(EQ_FREQS[i], v, 1.414, SR48 as f64),
            );
        }
    }
    if o.mute_b > o.mute_a && o.mute_a >= 0.0 {
        let a = (o.mute_a * SR48 as f64) as usize;
        let b = (o.mute_b * SR48 as f64).ceil() as usize;
        let end = b.min(buf.len());
        if a < end {
            for s in &mut buf[a..end] {
                *s = 0.0;
            }
        }
    }
    if o.gate_db < 0.0 {
        apply_gate(&mut buf, SR48, o.gate_db, o.gate_ratio);
    }
    if o.normalize {
        apply_loudnorm(&mut buf, SR48, clamp(o.loudnorm_i, -24.0, -6.0));
    }
    let gain = clamp(o.output_gain, 0.0, 16.0);
    if (gain - 1.0).abs() > 0.001 {
        for s in buf.iter_mut() {
            *s = (*s as f64 * gain) as f32;
        }
        if gain > 1.0 {
            // Boost sonrası tepeleri sınırla (clip'lemeden)
            limit_peaks(&mut buf, SR48, 10f64.powf(-1.5 / 20.0));
        }
    }
    Ok(buf)
}

pub struct EnhanceOut {
    pub data: Vec<u8>,
    pub filename: String,
    pub content_type: String,
}

/// Preset + ayarlar -> motor parametreleri (GUI, CLI ve MCP ortak çekirdeği)
pub fn enhance_params_for(
    p: &crate::presets::Preset,
    noise_pct: f64,
    highpass: f64,
    voice_pct: f64,
    eq: &[f64; 5],
    mute_a: f64,
    mute_b: f64,
) -> Value {
    let eq_gains = eq.iter().map(|g| g.to_string()).collect::<Vec<_>>().join(",");
    json!({
        "engine": p.engine,
        "mix": (noise_pct / 100.0).clamp(0.0, 1.0),
        "highpass": highpass,
        "lowpass": 0,
        "normalize": false,
        "loudnorm_i": -16.0,
        "output_gain": voice_pct / 100.0,
        "format": "wav",
        "df_postfilter": p.df_postfilter,
        "df_atten": p.df_atten,
        "df_beta": p.df_beta,
        "resemble_lambd": p.resemble_lambd,
        "resemble_denoise_only": p.resemble_denoise_only,
        "resemble_nfe": p.resemble_nfe,
        "resemble_tau": p.resemble_tau,
        "dpdfnet_attn": p.dpdf_atten,
        "gate": p.gate_db,
        "gate_ratio": p.gate_ratio,
        "eq_gains": eq_gains,
        "mute_a": mute_a,
        "mute_b": mute_b,
    })
}

pub fn enhance_file(
    params: &Value,
    file_name: &str,
    bytes: &[u8],
) -> Result<EnhanceOut, String> {

    let engine = get_string(&params, "engine", "deepfilternet").to_lowercase();
    let mix = clamp(get_f64(&params, "mix", 0.85), 0.0, 1.0);
    let mut highpass = get_f64(&params, "highpass", 0.0);
    let mut lowpass = get_f64(&params, "lowpass", 0.0);
    if get_string(&params, "highpass", "") == "1" {
        highpass = 80.0;
    }
    if get_string(&params, "lowpass", "") == "1" {
        lowpass = 12000.0;
    }
    let normalize = get_bool(&params, "normalize");
    let loudnorm_i = clamp(get_f64(&params, "loudnorm_i", -16.0), -24.0, -6.0);
    let eq_gains = get_string(&params, "eq_gains", "");
    let mute_a = get_f64(&params, "mute_a", -1.0).max(0.0);
    let mute_b = get_f64(&params, "mute_b", -1.0).max(0.0);
    let gate_db = clamp(get_f64(&params, "gate", 0.0), -60.0, 0.0);
    let gate_ratio = clamp(get_f64(&params, "gate_ratio", 6.0), 1.0, 20.0);
    // Çıktı her zaman WAV (mp3 kodlayıcı gömülü değil)
    let df_postfilter = get_bool(&params, "df_postfilter");
    let df_atten = clamp(get_f64(&params, "df_atten", 100.0), 0.0, 100.0);
    let df_beta = clamp(get_f64(&params, "df_beta", 0.02), 0.0, 0.1);
    let resemble_only = get_bool(&params, "resemble_denoise_only");
    let resemble_lambd = clamp(get_f64(&params, "resemble_lambd", 0.5), 0.0, 1.0);
    let resemble_nfe = clamp(get_f64(&params, "resemble_nfe", 32.0), 1.0, 64.0).round() as i64;
    let resemble_tau = clamp(get_f64(&params, "resemble_tau", 0.5), 0.0, 1.0);
    let dpdf_attn = clamp(get_f64(&params, "dpdfnet_attn", -1.0), -1.0, 100.0);
    let output_gain = clamp(get_f64(&params, "output_gain", 1.0), 0.0, 16.0);

    let input_name = safe_name(&file_name);
    let id = Uuid::new_v4().to_string();
    let tmp = std::env::temp_dir().join("dialogue-clean");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let work_wav = tmp.join(format!("{}-work.wav", id));
    let cleaned_wav = tmp.join(format!("{}-clean.wav", id));
    let df_out_dir = tmp.join(format!("{}-dfout", id));

    if bytes.len() > 200 * 1024 * 1024 {
        return Err("Dosya çok büyük (max 200MB)".to_string());
    }
    if bytes.is_empty() {
        return Err("Boş dosya".to_string());
    }
    // Girişi 48k mono float'a çöz (ffmpeg yerine Rust içi)
    let dry48 = decode_to_mono48k(bytes)?;
    if dry48.is_empty() {
        return Err("Boş dosya".to_string());
    }
    std::fs::write(&work_wav, encode_wav_pcm16(&dry48, SR48)).map_err(|e| e.to_string())?;

    let post = PostOpts {
        highpass,
        lowpass,
        normalize,
        loudnorm_i,
        eq_gains: eq_gains.clone(),
        mute_a,
        mute_b,
        gate_db,
        gate_ratio,
        mix,
        output_gain,
    };

    let result: Result<Vec<f32>, String> = (|| {
        match engine.as_str() {
            "deepfilternet" => {
                let bin = df_bin_embedded()?;
                std::fs::create_dir_all(&df_out_dir).map_err(|e| e.to_string())?;
                let mut args: Vec<String> = vec![
                    "-o".into(),
                    df_out_dir.to_string_lossy().to_string(),
                    "-D".into(),
                    "-a".into(),
                    df_atten.to_string(),
                ];
                if df_postfilter {
                    args.push("--pf".into());
                    args.push("--pf-beta".into());
                    args.push(df_beta.to_string());
                }
                args.push(work_wav.to_string_lossy().to_string());
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                run_cmd(&bin.to_string_lossy(), &refs)?;
                let mut outs: Vec<PathBuf> = std::fs::read_dir(&df_out_dir)
                    .map_err(|e| e.to_string())?
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.extension()
                            .map(|x| x.to_string_lossy().to_lowercase() == "wav")
                            .unwrap_or(false)
                    })
                    .collect();
                outs.sort();
                let df_out = outs.into_iter().next().ok_or("DeepFilterNet çıktı üretmedi")?;
                post_process_rust(&df_out, &dry48, &post)
            }
            "dpdfnet" => {
                let (prog, mut prefix) = python_cmd().ok_or("Python bulunamadı")?;
                let script = py_script("denoise_dpdfnet.py", DPDFNET_PY)?;
                let mut args: Vec<String> = prefix.clone();
                args.push(script.to_string_lossy().to_string());
                args.push(work_wav.to_string_lossy().to_string());
                args.push(cleaned_wav.to_string_lossy().to_string());
                args.push("--attn-limit-db".into());
                args.push(dpdf_attn.to_string());
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                run_cmd(&prog, &refs)?;
                prefix.clear();
                post_process_rust(&cleaned_wav, &dry48, &post)
            }
            "resemble" => {
                let (prog, prefix) = python_cmd().ok_or("Python bulunamadı")?;
                let script = py_script("denoise_resemble.py", RESEMBLE_PY)?;
                let mut args: Vec<String> = prefix.clone();
                args.push(script.to_string_lossy().to_string());
                args.push(work_wav.to_string_lossy().to_string());
                args.push(cleaned_wav.to_string_lossy().to_string());
                args.push("--lambd".into());
                args.push(resemble_lambd.to_string());
                args.push("--nfe".into());
                args.push(resemble_nfe.to_string());
                args.push("--tau".into());
                args.push(resemble_tau.to_string());
                if resemble_only {
                    args.push("--denoise-only".into());
                }
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                run_cmd(&prog, &refs)?;
                post_process_rust(&cleaned_wav, &dry48, &post)
            }
            other => Err(format!("Bilinmeyen motor: {}", other)),
        }
    })();

    let cleanup = || {
        let _ = std::fs::remove_file(&work_wav);
        let _ = std::fs::remove_file(&cleaned_wav);
        let _ = std::fs::remove_dir_all(&df_out_dir);
    };

    match result {
        Ok(buf) => {
            let data = encode_wav_pcm16(&buf, SR48);
            let base = Path::new(&input_name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "audio".to_string());
            let out = EnhanceOut {
                data,
                filename: format!("{}-clean.wav", base),
                content_type: "audio/wav".to_string(),
            };
            cleanup();
            Ok(out)
        }
        Err(e) => {
            cleanup();
            Err(e)
        }
    }
}


#[cfg(test)]
mod engine_tests {
    use super::*;

    #[test]
    fn preview_engines_run() {
        let sr = 48000u32;
        let samples: Vec<f32> = (0..sr as usize * 3)
            .map(|i| ((i as f32) * 0.01).sin() * 0.3 + ((i as f32) * 0.37).sin() * 0.1)
            .collect();
        let wav = encode_wav_pcm16(&samples, sr);
        for engine in ["dpdfnet", "resemble", "deepfilternet"] {
            let params = json!({
                "engine": engine,
                "mix": 1.0,
                "normalize": false,
                "output_gain": 1.0,
                "format": "wav",
            });
            let out = enhance_file(&params, "test.wav", &wav)
                .unwrap_or_else(|e| panic!("{} failed: {}", engine, e));
            let (mono, osr) = decode_mono(&out.data).unwrap();
            assert!(osr == 48000, "{} sr={}", engine, osr);
            assert!(
                mono.len() > sr as usize,
                "{} output too short: {}",
                engine,
                mono.len()
            );
            eprintln!("{} ok: {} samples", engine, mono.len());
        }
    }

    #[test]
    fn presets_distinct_outputs() {
        let path = std::env::var("DC_TEST_SAMPLE")
            .unwrap_or_else(|_| "C:\\Users\\gurkanerol\\Desktop\\ses.mp3".to_string());
        let Ok(bytes) = std::fs::read(&path) else {
            eprintln!("sample yok, test atlandi: {}", path);
            return;
        };
        let (mono, sr) = decode_mono(&bytes).unwrap();
        if mono.len() < sr as usize * 6 {
            eprintln!("sample cok kisa ({}), test atlandi", mono.len());
            return;
        }
        let a = (2.0 * sr as f64) as usize;
        let b = ((14.0 * sr as f64) as usize).min(mono.len());
        let seg = encode_wav_pcm16(&mono[a..b], sr);
        let rms_db = |s: &[f32]| -> f64 {
            let m = s.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>()
                / s.len().max(1) as f64;
            10.0 * m.log10()
        };
        let dry_rms = rms_db(&mono[a..b]);
        eprintln!("dry RMS={:.1} dBFS", dry_rms);
        let mut outs: Vec<(String, Vec<f32>)> = Vec::new();
        for p in crate::presets::presets() {
            let params = json!({
                "engine": p.engine,
                "mix": p.noise / 100.0,
                "highpass": p.highpass,
                "lowpass": 0,
                "normalize": false,
                "output_gain": 1.0,
                "format": "wav",
                "df_postfilter": p.df_postfilter,
                "df_atten": p.df_atten,
                "df_beta": p.df_beta,
                "resemble_lambd": p.resemble_lambd,
                "resemble_denoise_only": p.resemble_denoise_only,
                "resemble_nfe": p.resemble_nfe,
                "resemble_tau": p.resemble_tau,
                "dpdfnet_attn": p.dpdf_atten,
                "gate": p.gate_db,
                "gate_ratio": p.gate_ratio,
                "eq_gains": "0,0,0,0,0",
                "mute_a": -1.0,
                "mute_b": -1.0,
            });
            let out = enhance_file(&params, "seg.wav", &seg)
                .unwrap_or_else(|e| panic!("{} failed: {}", p.id, e));
            let (m, _sr) = decode_mono(&out.data).unwrap();
            eprintln!(
                "{} ({}/{}): RMS={:.1} dBFS (dry fark {:.1} dB)",
                p.id,
                p.engine,
                p.name_en,
                rms_db(&m),
                rms_db(&m) - dry_rms
            );
            outs.push((p.id.to_string(), m));
        }
        // Aynı motor içindeki presetler ve motorlar arası fark: normalize edilmiş fark RMS oranı
        let rel_diff = |x: &[f32], y: &[f32]| -> f64 {
            let n = x.len().min(y.len());
            let d: f64 = (0..n).map(|i| {
                let dd = x[i] as f64 - y[i] as f64;
                dd * dd
            }).sum::<f64>()
                / n.max(1) as f64;
            let s: f64 = (0..n).map(|i| (x[i] as f64) * (x[i] as f64)).sum::<f64>()
                / n.max(1) as f64;
            (d / s.max(1e-12)).sqrt()
        };
        for w in outs.windows(2) {
            eprintln!(
                "fark {} vs {}: {:.3}",
                w[0].0,
                w[1].0,
                rel_diff(&w[0].1, &w[1].1)
            );
        }
    }
}

pub fn health() -> Value {
    let python = python_cmd();
    let df_ok = df_bin_embedded().is_ok();
    json!({
        "ok": df_ok,
        "hasFfmpeg": true,
        "hasPython": python.is_some(),
        "hasDF": df_ok,
        "hasResemble": true,
        "hasDPDFNet": true,
        "ffmpeg": "internal",
        "deepFilter": "embedded",
    })
}
