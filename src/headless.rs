//! Başsız modlar: CLI (`clean`, `presets`) ve MCP sunucusu (`--mcp`).
//! GUI ile aynı motor çekirdeğini kullanır (engine::enhance_file).

use crate::engine;
use crate::presets::{presets, Preset, Tier};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub const VERSION: &str = "1.0.0";
const DEFAULT_PRESET: &str = "df_voice_clean";

const HELP: &str = "\
Dialogue Clean — local speech cleaning (no GUI in headless modes)

Usage:
  dialogue-clean                    Open the GUI (default)
  dialogue-clean clean <input> [options]
  dialogue-clean presets [--json]   List presets
  dialogue-clean --mcp              Run as MCP server (stdio, for AI agents)
  dialogue-clean --version

clean options:
  --preset <id|name>   preset id (see `presets`) or display name (default: Podcast)
  --eq \"g1,g2,g3,g4,g5\"  5 EQ gains in dB: 60, 250, 1k, 4k, 12k (default: 0,0,0,0,0)
  --boost <dB>         manual boost -10..+18 (default: 0)
  -o, --output <path>  output WAV path (default: <input>-clean.wav next to the input)
  --overwrite          allow overwriting the output file (default: auto-suffix)
  --json               print machine-readable JSON result
  -h, --help           this help
";

pub fn is_headless(args: &[String]) -> bool {
    matches!(
        args.get(1).map(|s| s.as_str()),
        Some("--mcp" | "clean" | "presets" | "--help" | "-h" | "help" | "--version" | "-V")
    )
}

#[cfg(windows)]
fn attach_console() {
    // GUI subsystem exe: komut satırı çıktısının terminalde görünmesi için
    unsafe {
        extern "system" {
            fn AttachConsole(pid: u32) -> i32;
        }
        AttachConsole(u32::MAX);
    }
}

#[cfg(not(windows))]
fn attach_console() {}

pub fn run(args: &[String]) -> i32 {
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("");
    if mode == "--mcp" {
        // MCP stdio boruları miras alınır; konsol eklemeye gerek yok
        return mcp_server();
    }
    attach_console();
    match mode {
        "clean" => cli_clean(&args[2..]),
        "presets" => {
            cli_presets(args.iter().any(|a| a == "--json"));
            0
        }
        "--version" | "-V" => {
            println!("dialogue-clean {}", VERSION);
            0
        }
        _ => {
            print!("{}", HELP);
            0
        }
    }
}

// ---------------- ortak çekirdek ----------------

pub struct CleanResult {
    pub output_path: PathBuf,
    pub preset_id: String,
    pub engine: String,
    pub duration_sec: f64,
    pub bytes: usize,
}

fn tier_name(t: Tier) -> &'static str {
    match t {
        Tier::Light => "light",
        Tier::Medium => "medium",
        Tier::Orange => "podcast",
        Tier::Full => "full",
    }
}

fn engine_name(engine: &str) -> &'static str {
    match engine {
        "resemble" => "Resemble Enhance",
        "dpdfnet" => "DPDFNet",
        _ => "DeepFilterNet",
    }
}

fn find_preset(query: &str) -> Result<Preset, String> {
    let all = presets();
    if let Some(p) = all.iter().find(|p| p.id == query) {
        return Ok(p.clone());
    }
    if let Some(p) = all.iter().find(|p| {
        p.name_en.eq_ignore_ascii_case(query) || p.name_tr.eq_ignore_ascii_case(query)
    }) {
        return Ok(p.clone());
    }
    Err(format!(
        "unknown preset '{}' (run `dialogue-clean presets` for ids)",
        query
    ))
}

fn unique_path(dest: &Path) -> PathBuf {
    if !dest.exists() {
        return dest.to_path_buf();
    }
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let ext = dest
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "wav".to_string());
    let parent = dest.parent().map(|p| p.to_path_buf());
    let mut n = 1;
    loop {
        let name = format!("{} ({}).{}", stem, n, ext);
        let cand = match &parent {
            Some(dir) => dir.join(name),
            None => PathBuf::from(name),
        };
        if !cand.exists() {
            return cand;
        }
        n += 1;
    }
}

fn default_output(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio".to_string());
    let name = format!("{}-clean.wav", stem);
    match input.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(name),
        _ => PathBuf::from(name),
    }
}

pub fn run_clean(
    input: &Path,
    preset_query: &str,
    eq: [f64; 5],
    boost_db: f64,
    output: Option<PathBuf>,
    overwrite: bool,
) -> Result<CleanResult, String> {
    let preset = find_preset(preset_query)?;
    let bytes = std::fs::read(input)
        .map_err(|e| format!("cannot read {}: {}", input.display(), e))?;
    if bytes.is_empty() {
        return Err("empty file".to_string());
    }
    if bytes.len() > 200 * 1024 * 1024 {
        return Err(format!(
            "file too large ({} MB, max 200 MB)",
            bytes.len() / 1024 / 1024
        ));
    }
    let file_name = input
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio.wav".to_string());
    let params = engine::enhance_params_for(
        &preset,
        preset.noise,
        preset.highpass,
        preset.voice,
        &eq,
        -1.0,
        -1.0,
    );
    let out = engine::enhance_file(&params, &file_name, &bytes)?;
    let mut data = out.data;
    if boost_db.abs() > 0.01 {
        let mut samples = engine::decode_mono(&data)
            .map_err(|e| format!("cannot decode engine output: {}", e))?;
        engine::apply_boost(&mut samples.0, samples.1, boost_db);
        data = engine::encode_wav_pcm16(&samples.0, samples.1);
    }
    let duration_sec = engine::decode_mono(&data)
        .map(|(m, sr)| m.len() as f64 / sr.max(1) as f64)
        .unwrap_or(0.0);
    let want = output.unwrap_or_else(|| default_output(input));
    let dest = if overwrite {
        want
    } else {
        unique_path(&want)
    };
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
    }
    std::fs::write(&dest, &data)
        .map_err(|e| format!("cannot write {}: {}", dest.display(), e))?;
    Ok(CleanResult {
        output_path: dest,
        preset_id: preset.id.to_string(),
        engine: engine_name(preset.engine).to_string(),
        duration_sec,
        bytes: data.len(),
    })
}

fn presets_json() -> Value {
    json!(presets()
        .iter()
        .map(|p| json!({
            "id": p.id,
            "name": p.name_en,
            "engine": engine_name(p.engine),
            "engine_id": p.engine,
            "tier": tier_name(p.tier),
            "note": p.note_en,
        }))
        .collect::<Vec<_>>())
}

// ---------------- CLI ----------------

fn cli_presets(as_json: bool) {
    if as_json {
        println!("{}", presets_json());
        return;
    }
    for p in presets() {
        println!(
            "{:<18} {:<18} {:<8} {}",
            p.id,
            p.name_en,
            tier_name(p.tier),
            engine_name(p.engine)
        );
    }
}

fn parse_eq(s: &str) -> Result<[f64; 5], String> {
    let parts: Vec<f64> = s
        .split(',')
        .map(|x| {
            x.trim()
                .parse::<f64>()
                .map_err(|_| format!("invalid EQ gain '{}'", x.trim()))
        })
        .collect::<Result<_, _>>()?;
    if parts.len() != 5 {
        return Err(format!(
            "EQ needs 5 comma-separated gains (60,250,1k,4k,12k), got {}",
            parts.len()
        ));
    }
    let mut eq = [0.0; 5];
    for (i, v) in parts.iter().enumerate() {
        eq[i] = v.clamp(-12.0, 12.0);
    }
    Ok(eq)
}

fn cli_clean(args: &[String]) -> i32 {
    let mut input: Option<PathBuf> = None;
    let mut preset = DEFAULT_PRESET.to_string();
    let mut eq = [0.0; 5];
    let mut boost_db = 0.0f64;
    let mut output: Option<PathBuf> = None;
    let mut overwrite = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut next_val = |flag: &str, i: &mut usize| -> Result<String, String> {
            if *i + 1 >= args.len() {
                return Err(format!("{} needs a value", flag));
            }
            *i += 1;
            Ok(args[*i].clone())
        };
        match a.as_str() {
            "-h" | "--help" => {
                print!("{}", HELP);
                return 0;
            }
            "--preset" => match next_val("--preset", &mut i) {
                Ok(v) => preset = v,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return 1;
                }
            },
            "--eq" => match next_val("--eq", &mut i) {
                Ok(v) => match parse_eq(&v) {
                    Ok(parsed) => eq = parsed,
                    Err(e) => {
                        eprintln!("error: {}", e);
                        return 1;
                    }
                },
                Err(e) => {
                    eprintln!("error: {}", e);
                    return 1;
                }
            },
            "--boost" => match next_val("--boost", &mut i) {
                Ok(v) => match v.parse::<f64>() {
                    Ok(b) => boost_db = b.clamp(-10.0, 18.0),
                    Err(_) => {
                        eprintln!("error: invalid boost '{}'", v);
                        return 1;
                    }
                },
                Err(e) => {
                    eprintln!("error: {}", e);
                    return 1;
                }
            },
            "-o" | "--output" => match next_val("--output", &mut i) {
                Ok(v) => output = Some(PathBuf::from(v)),
                Err(e) => {
                    eprintln!("error: {}", e);
                    return 1;
                }
            },
            "--overwrite" => overwrite = true,
            "--json" => as_json = true,
            other if other.starts_with('-') => {
                eprintln!("error: unknown option '{}'\n\n{}", other, HELP);
                return 1;
            }
            other => {
                if input.is_some() {
                    eprintln!("error: unexpected extra argument '{}'", other);
                    return 1;
                }
                input = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }

    let Some(input) = input else {
        eprintln!("error: missing input file\n\n{}", HELP);
        return 1;
    };
    match run_clean(&input, &preset, eq, boost_db, output, overwrite) {
        Ok(r) => {
            if as_json {
                println!(
                    "{}",
                    json!({
                        "output_path": r.output_path.to_string_lossy(),
                        "preset": r.preset_id,
                        "engine": r.engine,
                        "duration_sec": (r.duration_sec * 100.0).round() / 100.0,
                        "bytes": r.bytes,
                    })
                );
            } else {
                println!(
                    "Cleaned: {} (preset {}, {}, {:.2} s)",
                    r.output_path.display(),
                    r.preset_id,
                    r.engine,
                    r.duration_sec
                );
            }
            0
        }
        Err(e) => {
            eprintln!("error: {}", e);
            1
        }
    }
}

// ---------------- MCP (stdio, JSON-RPC 2.0) ----------------

fn mcp_tools() -> Value {
    json!([
        {
            "name": "clean_audio",
            "description": "Clean a speech audio file locally with a Dialogue Clean preset and write a WAV (48 kHz mono) output. DeepFilterNet presets work standalone; Resemble/DPDFNet presets need system Python 3.12 with requirements.txt installed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_path": {"type": "string", "description": "Path to the input audio file (mp3, wav, flac, ...)"},
                    "preset": {"type": "string", "description": "Preset id or display name, e.g. df_voice_clean (default), df_balanced, df_max, resemble_max, resemble_clean, resemble_safe, dpdf_lossless, dpdf_balanced, dpdf_max", "default": "df_voice_clean"},
                    "output_path": {"type": "string", "description": "Output WAV path. Default: <input>-clean.wav next to the input."},
                    "overwrite": {"type": "boolean", "description": "Overwrite output if it exists (default false: auto-suffix (1), (2), ...)", "default": false},
                    "boost_db": {"type": "number", "description": "Manual boost in dB, -10..+18 (default 0). Applied with a peak limiter.", "default": 0},
                    "eq": {"type": "array", "items": {"type": "number"}, "description": "5 EQ gains in dB for 60/250/1k/4k/12k bands, each -12..+12 (default all 0)." }
                },
                "required": ["input_path"]
            }
        },
        {
            "name": "clean_batch",
            "description": "Clean multiple audio files in one call (processed sequentially on the server). Prefer chunks of at most ~20 files per call for long recordings. Returns per-file results with successes and errors.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "input_paths": {"type": "array", "items": {"type": "string"}, "description": "Paths to input audio files (max 100 per call)"},
                    "preset": {"type": "string", "description": "Preset id or display name (default df_voice_clean)", "default": "df_voice_clean"},
                    "output_dir": {"type": "string", "description": "Folder for outputs (<name>-clean.wav files). Default: next to each input."},
                    "overwrite": {"type": "boolean", "description": "Overwrite outputs if they exist (default false: auto-suffix)", "default": false},
                    "boost_db": {"type": "number", "description": "Manual boost in dB, -10..+18 (default 0)", "default": 0},
                    "eq": {"type": "array", "items": {"type": "number"}, "description": "5 EQ gains in dB for 60/250/1k/4k/12k bands (default all 0)"}
                },
                "required": ["input_paths"]
            }
        },
        {
            "name": "list_presets",
            "description": "List all 9 Dialogue Clean presets with ids, engines and tiers.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "health",
            "description": "Report engine availability (embedded DeepFilterNet, Python for Resemble/DPDFNet).",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "list_models",
            "description": "List the models Dialogue Clean connects to (DeepFilterNet 3, Resemble Enhance, DPDFNet) with availability status, requirements and the presets using each model.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ])
}

fn mcp_tool_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{"type": "text", "text": text}],
        "isError": is_error,
    })
}

fn models_json() -> Value {
    let health = engine::health();
    let df_ok = health.get("deepFilter").and_then(|v| v.as_str()) == Some("embedded");
    let py_ok = health.get("hasPython").and_then(|v| v.as_bool()).unwrap_or(false);
    let presets_for = |engine_id: &str| -> Vec<Value> {
        presets()
            .iter()
            .filter(|p| p.engine == engine_id)
            .map(|p| json!({"id": p.id, "name": p.name_en, "tier": tier_name(p.tier)}))
            .collect()
    };
    json!({
        "models": [
            {
                "id": "deepfilternet",
                "name": "DeepFilterNet 3",
                "engine_id": "deepfilternet",
                "available": df_ok,
                "status": if df_ok { "embedded in exe (offline)" } else { "not found" },
                "sample_rate": 48000,
                "requires": "none (embedded binary)",
                "presets": presets_for("deepfilternet"),
            },
            {
                "id": "resemble",
                "name": "Resemble Enhance",
                "engine_id": "resemble",
                "available": py_ok,
                "status": if py_ok { "python ready (model downloads on first use)" } else { "python 3.12 not found" },
                "sample_rate": 48000,
                "requires": "Python 3.12 + requirements.txt (torch, resemble-enhance, ...); GPU recommended",
                "presets": presets_for("resemble"),
            },
            {
                "id": "dpdfnet",
                "name": "DPDFNet",
                "engine_id": "dpdfnet",
                "available": py_ok,
                "status": if py_ok { "python ready (model ~14 MB downloads on first use)" } else { "python 3.12 not found" },
                "sample_rate": 48000,
                "requires": "Python 3.12 + requirements.txt (dpdfnet, onnxruntime-gpu, ...)",
                "presets": presets_for("dpdfnet"),
            },
        ]
    })
}

fn mcp_eq(args: &Value) -> Result<[f64; 5], String> {
    let mut eq = [0.0; 5];
    if let Some(arr) = args.get("eq").and_then(|v| v.as_array()) {
        if arr.len() != 5 {
            return Err("eq must have exactly 5 numbers (60,250,1k,4k,12k)".to_string());
        }
        for (i, v) in arr.iter().enumerate() {
            eq[i] = v.as_f64().unwrap_or(0.0).clamp(-12.0, 12.0);
        }
    }
    Ok(eq)
}

fn mcp_call(params: &Value) -> Value {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    match name {
        "list_presets" => mcp_tool_result(presets_json().to_string(), false),
        "list_models" => mcp_tool_result(models_json().to_string(), false),
        "health" => mcp_tool_result(engine::health().to_string(), false),
        "clean_audio" => {
            let Some(input_path) = args.get("input_path").and_then(|v| v.as_str()) else {
                return mcp_tool_result("input_path is required".to_string(), true);
            };
            let preset = args
                .get("preset")
                .and_then(|v| v.as_str())
                .unwrap_or(DEFAULT_PRESET);
            let output = args
                .get("output_path")
                .and_then(|v| v.as_str())
                .map(PathBuf::from);
            let overwrite = args
                .get("overwrite")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let boost_db = args
                .get("boost_db")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .clamp(-10.0, 18.0);
            let eq = match mcp_eq(&args) {
                Ok(eq) => eq,
                Err(e) => return mcp_tool_result(e, true),
            };
            match run_clean(
                Path::new(input_path),
                preset,
                eq,
                boost_db,
                output,
                overwrite,
            ) {
                Ok(r) => mcp_tool_result(
                    json!({
                        "output_path": r.output_path.to_string_lossy(),
                        "preset": r.preset_id,
                        "engine": r.engine,
                        "duration_sec": (r.duration_sec * 100.0).round() / 100.0,
                        "bytes": r.bytes,
                    })
                    .to_string(),
                    false,
                ),
                Err(e) => mcp_tool_result(e, true),
            }
        }
        "clean_batch" => {
            let Some(paths) = args.get("input_paths").and_then(|v| v.as_array()) else {
                return mcp_tool_result("input_paths (array) is required".to_string(), true);
            };
            if paths.is_empty() {
                return mcp_tool_result("input_paths is empty".to_string(), true);
            }
            if paths.len() > 100 {
                return mcp_tool_result(
                    "too many files in one call (max 100); chunk the batch".to_string(),
                    true,
                );
            }
            let preset = args
                .get("preset")
                .and_then(|v| v.as_str())
                .unwrap_or(DEFAULT_PRESET);
            let output_dir = args
                .get("output_dir")
                .and_then(|v| v.as_str())
                .map(PathBuf::from);
            let overwrite = args
                .get("overwrite")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let boost_db = args
                .get("boost_db")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .clamp(-10.0, 18.0);
            let eq = match mcp_eq(&args) {
                Ok(eq) => eq,
                Err(e) => return mcp_tool_result(e, true),
            };
            let mut results: Vec<Value> = Vec::new();
            let mut succeeded = 0usize;
            for p in paths {
                let Some(input_path) = p.as_str() else {
                    results.push(json!({"input_path": p, "error": "path is not a string"}));
                    continue;
                };
                let output = output_dir.as_ref().map(|dir| {
                    let stem = Path::new(input_path)
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "audio".to_string());
                    dir.join(format!("{}-clean.wav", stem))
                });
                match run_clean(Path::new(input_path), preset, eq, boost_db, output, overwrite) {
                    Ok(r) => {
                        succeeded += 1;
                        results.push(json!({
                            "input_path": input_path,
                            "output_path": r.output_path.to_string_lossy(),
                            "preset": r.preset_id,
                            "engine": r.engine,
                            "duration_sec": (r.duration_sec * 100.0).round() / 100.0,
                            "bytes": r.bytes,
                        }));
                    }
                    Err(e) => results.push(json!({"input_path": input_path, "error": e})),
                }
            }
            let failed = results.len() - succeeded;
            mcp_tool_result(
                json!({"results": results, "succeeded": succeeded, "failed": failed}).to_string(),
                succeeded == 0,
            )
        }
        other => mcp_tool_result(format!("unknown tool '{}'", other), true),
    }
}

fn mcp_handle(req: &Value) -> Option<Value> {
    let method = req.get("method")?.as_str()?;
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    if method.starts_with("notifications/") {
        return None;
    }
    let result_or_error = |result: Value| -> Value {
        json!({"jsonrpc": "2.0", "id": id, "result": result})
    };
    Some(match method {
        "initialize" => {
            let protocol = req
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(|v| v.as_str())
                .unwrap_or("2024-11-05");
            result_or_error(json!({
                "protocolVersion": protocol,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "dialogue-clean", "version": VERSION},
            }))
        }
        "ping" => result_or_error(json!({})),
        "tools/list" => result_or_error(json!({"tools": mcp_tools()})),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
            result_or_error(mcp_call(&params))
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("method not found: {}", other)},
        }),
    })
}

fn mcp_server() -> i32 {
    eprintln!("dialogue-clean MCP server ready (stdio)");
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => {
                let resp = json!({
                    "jsonrpc": "2.0", "id": Value::Null,
                    "error": {"code": -32700, "message": "parse error"},
                });
                let _ = writeln!(stdout, "{}", resp);
                let _ = stdout.flush();
                continue;
            }
        };
        if let Some(resp) = mcp_handle(&req) {
            let _ = writeln!(stdout, "{}", resp);
            let _ = stdout.flush();
        }
    }
    0
}
