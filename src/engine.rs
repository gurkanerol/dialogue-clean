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

pub fn ffmpeg_path() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("FFMPEG") {
        if !v.trim().is_empty() {
            return Some(PathBuf::from(v));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join(if cfg!(target_os = "windows") { "dialogue-ffmpeg.exe" } else { "dialogue-ffmpeg" });
            if p.exists() {
                return Some(p);
            }
        }
    }
    if let Some(p) = find_file("binaries/dialogue-ffmpeg.exe") {
        return Some(p);
    }
    if let Some(p) = find_file("dialogue-ffmpeg.exe") {
        return Some(p);
    }
    if let Some(p) = find_in_path(if cfg!(target_os = "windows") { "ffmpeg.exe" } else { "ffmpeg" }) {
        return Some(p);
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(up) = std::env::var("USERPROFILE") {
        cands.push(PathBuf::from(up).join("AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-9.1-full_build/bin/ffmpeg.exe"));
    }
    cands.push(PathBuf::from(r"C:\Program Files\ffmpeg\bin\ffmpeg.exe"));
    cands.into_iter().find(|p| p.exists())
}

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

fn eq_filters(gains_str: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, part) in gains_str.split(',').enumerate() {
        if i >= EQ_FREQS.len() {
            break;
        }
        let v = clamp(part.trim().parse::<f64>().unwrap_or(0.0), -12.0, 12.0);
        if v.abs() > 0.01 {
            out.push(format!(
                "equalizer=f={}:width_type=o:width=1:g={}",
                EQ_FREQS[i] as i64, v
            ));
        }
    }
    out
}

fn loudnorm_filter(i: f64) -> String {
    format!("loudnorm=I={}:TP=-1.5:LRA=11", clamp(i, -24.0, -8.0))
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

fn ensure_wav(ffmpeg: &Path, inp: &Path, out: &Path) -> Result<(), String> {
    run_cmd(
        &ffmpeg.to_string_lossy(),
        &[
            "-y",
            "-i",
            inp.to_str().ok_or("geçersiz yol")?,
            "-ac",
            "1",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
            out.to_str().ok_or("geçersiz yol")?,
        ],
    )?;
    Ok(())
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
    format: String,
    mix: f64,
    output_gain: f64,
}

fn post_process(
    ffmpeg: &Path,
    in_wav: &Path,
    out_path: &Path,
    original_wav: Option<&Path>,
    o: &PostOpts,
) -> Result<(), String> {
    let hp = o.highpass;
    let lp = o.lowpass;
    let m = clamp(o.mix, 0.0, 1.0);
    let gain = clamp(o.output_gain, 0.0, 2.0);
    let mut post: Vec<String> = Vec::new();
    if hp > 0.0 {
        post.push(format!("highpass=f={}", hp.round() as i64));
    }
    if lp > 0.0 {
        post.push(format!("lowpass=f={}", lp.round() as i64));
    }
    post.extend(eq_filters(&o.eq_gains));
    if o.mute_b > o.mute_a && o.mute_a >= 0.0 {
        post.push(format!(
            "volume=0:enable='between(t\\,{}\\,{})'",
            o.mute_a, o.mute_b
        ));
    }
    if o.gate_db < 0.0 {
        post.push(format!(
            "agate=threshold={}dB:ratio={}:attack=5:release=150",
            o.gate_db, o.gate_ratio
        ));
    }
    if o.normalize {
        post.push(loudnorm_filter(o.loudnorm_i));
    }
    if (gain - 1.0).abs() > 0.001 {
        post.push(format!("volume={:.3}", gain));
    }

    let mut args: Vec<String> = vec!["-y".into()];
    let use_mix = original_wav.is_some() && m < 0.999;
    if use_mix {
        let orig = original_wav.unwrap();
        args.push("-i".into());
        args.push(orig.to_string_lossy().to_string());
        args.push("-i".into());
        args.push(in_wav.to_string_lossy().to_string());
        let mut filter = format!(
            "[0:a][1:a]amix=inputs=2:weights={:.4} {:.4}:duration=first:normalize=0",
            1.0 - m,
            m
        );
        if !post.is_empty() {
            filter.push(',');
            filter.push_str(&post.join(","));
        }
        args.push("-filter_complex".into());
        args.push(filter);
    } else {
        args.push("-i".into());
        args.push(in_wav.to_string_lossy().to_string());
        if !post.is_empty() {
            args.push("-af".into());
            args.push(post.join(","));
        }
    }
    if o.format == "mp3" {
        args.push("-c:a".into());
        args.push("libmp3lame".into());
        args.push("-b:a".into());
        args.push("192k".into());
    } else {
        args.push("-c:a".into());
        args.push("pcm_s16le".into());
    }
    // loudnorm 192 kHz'e yükseltiyor; çıktıyı 48 kHz'e sabitle
    args.push("-ar".into());
    args.push("48000".into());
    args.push(out_path.to_string_lossy().to_string());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_cmd(&ffmpeg.to_string_lossy(), &arg_refs)?;
    Ok(())
}

pub struct EnhanceOut {
    pub data: Vec<u8>,
    pub filename: String,
    pub content_type: String,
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
    let loudnorm_i = clamp(get_f64(&params, "loudnorm_i", -16.0), -24.0, -8.0);
    let eq_gains = get_string(&params, "eq_gains", "");
    let mute_a = get_f64(&params, "mute_a", -1.0).max(0.0);
    let mute_b = get_f64(&params, "mute_b", -1.0).max(0.0);
    let gate_db = clamp(get_f64(&params, "gate", 0.0), -60.0, 0.0);
    let gate_ratio = clamp(get_f64(&params, "gate_ratio", 6.0), 1.0, 20.0);
    let format = if get_string(&params, "format", "wav").to_lowercase() == "mp3" {
        "mp3".to_string()
    } else {
        "wav".to_string()
    };
    let df_postfilter = get_bool(&params, "df_postfilter");
    let df_atten = clamp(get_f64(&params, "df_atten", 100.0), 0.0, 100.0);
    let df_beta = clamp(get_f64(&params, "df_beta", 0.02), 0.0, 0.1);
    let resemble_only = get_bool(&params, "resemble_denoise_only");
    let resemble_lambd = clamp(get_f64(&params, "resemble_lambd", 0.5), 0.0, 1.0);
    let resemble_nfe = clamp(get_f64(&params, "resemble_nfe", 32.0), 1.0, 64.0).round() as i64;
    let resemble_tau = clamp(get_f64(&params, "resemble_tau", 0.5), 0.0, 1.0);
    let dpdf_attn = clamp(get_f64(&params, "dpdfnet_attn", -1.0), -1.0, 100.0);
    let output_gain = clamp(get_f64(&params, "output_gain", 1.0), 0.0, 2.0);

    let ffmpeg = ffmpeg_path().ok_or("FFmpeg bulunamadı")?;
    let input_name = safe_name(&file_name);
    let id = Uuid::new_v4().to_string();
    let ext = Path::new(&input_name)
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "bin".to_string());
    let tmp = std::env::temp_dir().join("dialogue-clean");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let in_path = tmp.join(format!("{}-in.{}", id, ext));
    let work_wav = tmp.join(format!("{}-work.wav", id));
    let cleaned_wav = tmp.join(format!("{}-clean.wav", id));
    let out_path = tmp.join(format!("{}-out.{}", id, format));
    let df_out_dir = tmp.join(format!("{}-dfout", id));

    let bytes: &[u8] = bytes;
    if bytes.len() > 200 * 1024 * 1024 {
        return Err("Dosya çok büyük (max 200MB)".to_string());
    }
    if bytes.is_empty() {
        return Err("Boş dosya".to_string());
    }
    std::fs::write(&in_path, bytes).map_err(|e| e.to_string())?;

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
        format: format.clone(),
        mix,
        output_gain,
    };

    let result: Result<(), String> = (|| {
        match engine.as_str() {
            "deepfilternet" => {
                let bin = df_bin().ok_or("DeepFilterNet bulunamadı")?;
                std::fs::create_dir_all(&df_out_dir).map_err(|e| e.to_string())?;
                ensure_wav(&ffmpeg, &in_path, &work_wav)?;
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
                post_process(&ffmpeg, &df_out, &out_path, Some(&work_wav), &post)
            }
            "dpdfnet" => {
                let (prog, mut prefix) = python_cmd().ok_or("Python bulunamadı")?;
                let script = find_file("denoise_dpdfnet.py").ok_or("DPDFNet script bulunamadı")?;
                ensure_wav(&ffmpeg, &in_path, &work_wav)?;
                let mut args: Vec<String> = prefix.clone();
                args.push(script.to_string_lossy().to_string());
                args.push(work_wav.to_string_lossy().to_string());
                args.push(cleaned_wav.to_string_lossy().to_string());
                args.push("--attn-limit-db".into());
                args.push(dpdf_attn.to_string());
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                run_cmd(&prog, &refs)?;
                prefix.clear();
                post_process(&ffmpeg, &cleaned_wav, &out_path, Some(&work_wav), &post)
            }
            "resemble" => {
                let (prog, prefix) = python_cmd().ok_or("Python bulunamadı")?;
                let script = find_file("denoise_resemble.py").ok_or("Resemble script bulunamadı")?;
                ensure_wav(&ffmpeg, &in_path, &work_wav)?;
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
                post_process(&ffmpeg, &cleaned_wav, &out_path, Some(&work_wav), &post)
            }
            other => Err(format!("Bilinmeyen motor: {}", other)),
        }
    })();

    let cleanup = |extra: Option<&Path>| {
        for p in [&in_path, &work_wav, &cleaned_wav, &out_path] {
            let _ = std::fs::remove_file(p);
        }
        if let Some(d) = extra {
            let _ = std::fs::remove_dir_all(d);
        }
    };

    match result {
        Ok(()) => {
            let data = std::fs::read(&out_path).map_err(|e| e.to_string())?;
            let base = Path::new(&input_name)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "audio".to_string());
            let out = EnhanceOut {
                data,
                filename: format!("{}-clean.{}", base, format),
                content_type: if format == "mp3" {
                    "audio/mpeg".to_string()
                } else {
                    "audio/wav".to_string()
                },
            };
            cleanup(Some(&df_out_dir));
            Ok(out)
        }
        Err(e) => {
            cleanup(Some(&df_out_dir));
            Err(e)
        }
    }
}


pub fn health() -> Value {
    let ffmpeg = ffmpeg_path();
    let python = python_cmd();
    let df = df_bin();
    let resemble = find_file("denoise_resemble.py");
    let dpdf = find_file("denoise_dpdfnet.py");
    let has_ffmpeg = ffmpeg.is_some();
    let has_df = df.is_some();
    json!({
        "ok": has_ffmpeg && has_df,
        "hasFfmpeg": has_ffmpeg,
        "hasPython": python.is_some(),
        "hasDF": has_df,
        "hasResemble": resemble.is_some(),
        "hasDPDFNet": dpdf.is_some(),
        "ffmpeg": ffmpeg.map(|p| p.to_string_lossy().to_string()),
        "deepFilter": df.map(|p| p.to_string_lossy().to_string()),
    })
}
