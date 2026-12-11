//! MCP / CLI entegrasyonlarının kurulumu ve kaldırılması.
//! MCP: algılanan istemci yapılandırmalarına (Claude Desktop, Cursor,
//! Claude Code, OpenCode) `dialogue-clean --mcp` kaydı yazar/siler.
//! CLI: `%USERPROFILE%\.local\bin\dialogue-clean.cmd` shim'i oluşturur,
//! kullanıcı PATH'ine o klasörü ekler/çıkarır.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------- MCP ----------------

#[derive(Clone, Copy, PartialEq)]
enum McpKind {
    McpServers,
    OpenCode,
}

struct McpTarget {
    label: &'static str,
    path: PathBuf,
    kind: McpKind,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|s| !s.is_empty()))
        .map(PathBuf::from)
}

fn mcp_targets() -> Vec<McpTarget> {
    let mut out: Vec<McpTarget> = Vec::new();
    let mut push = |label: &'static str, path: PathBuf, kind: McpKind, out: &mut Vec<McpTarget>| {
        let parent_exists = path.parent().map(|p| p.is_dir()).unwrap_or(false);
        if path.exists() || parent_exists {
            out.push(McpTarget { label, path, kind });
        }
    };
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            push(
                "Claude Desktop",
                PathBuf::from(&appdata).join("Claude").join("claude_desktop_config.json"),
                McpKind::McpServers,
                &mut out,
            );
        }
    }
    if let Some(home) = home_dir() {
        push(
            "Cursor",
            home.join(".cursor").join("mcp.json"),
            McpKind::McpServers,
            &mut out,
        );
        push("Claude Code", home.join(".claude.json"), McpKind::McpServers, &mut out);
        push(
            "OpenCode",
            home.join(".config").join("opencode").join("opencode.json"),
            McpKind::OpenCode,
            &mut out,
        );
    }
    out
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{} okunamadı: {}", path.display(), e))?;
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(format!("{} bir JSON nesnesi değil", path.display())),
        Err(e) => Err(format!("{} çözümlenemedi: {}", path.display(), e)),
    }
}

fn section_mut<'a>(root: &'a mut Map<String, Value>, key: &str, path: &Path) -> Result<&'a mut Map<String, Value>, String> {
    let entry = root.entry(key.to_string()).or_insert_with(|| Value::Object(Map::new()));
    match entry {
        Value::Object(m) => Ok(m),
        _ => Err(format!("{} içinde '{}' bir nesne değil", path.display(), key)),
    }
}

fn install_into_file(path: &Path, kind: McpKind, exe: &Path) -> Result<(), String> {
    let mut root = read_json_object(path)?;
    let exe_s = exe.to_string_lossy().to_string();
    match kind {
        McpKind::McpServers => {
            let servers = section_mut(&mut root, "mcpServers", path)?;
            servers.insert(
                "dialogue-clean".to_string(),
                json!({"command": exe_s, "args": ["--mcp"]}),
            );
        }
        McpKind::OpenCode => {
            let mcp = section_mut(&mut root, "mcp", path)?;
            mcp.insert(
                "dialogue-clean".to_string(),
                json!({"type": "local", "command": [exe_s, "--mcp"], "enabled": true}),
            );
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("{} klasörü oluşturulamadı: {}", parent.display(), e))?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("yapılandırma yazılamadı: {}", e))?;
    std::fs::write(path, format!("{}\n", text))
        .map_err(|e| format!("{} yazılamadı: {}", path.display(), e))
}

fn remove_from_file(path: &Path, kind: McpKind) -> Result<bool, String> {
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object(path)?;
    let key = match kind {
        McpKind::McpServers => "mcpServers",
        McpKind::OpenCode => "mcp",
    };
    let removed = match root.get_mut(key) {
        Some(Value::Object(m)) => m.remove("dialogue-clean").is_some(),
        _ => false,
    };
    if removed {
        let text = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|e| format!("yapılandırma yazılamadı: {}", e))?;
        std::fs::write(path, format!("{}\n", text))
            .map_err(|e| format!("{} yazılamadı: {}", path.display(), e))?;
    }
    Ok(removed)
}

pub fn install_mcp() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("exe yolu alınamadı: {}", e))?;
    let targets = mcp_targets();
    if targets.is_empty() {
        return Err(
            "MCP istemci yapılandırma klasörü bulunamadı (Claude Desktop / Cursor / Claude Code / OpenCode)"
                .to_string(),
        );
    }
    let mut done: Vec<&str> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for t in &targets {
        match install_into_file(&t.path, t.kind, &exe) {
            Ok(()) => done.push(t.label),
            Err(e) => errors.push(e),
        }
    }
    if done.is_empty() {
        return Err(errors.join("; "));
    }
    let mut msg = format!("MCP installed in: {}", done.join(", "));
    if !errors.is_empty() {
        msg.push_str(&format!(" (hatalar: {})", errors.join("; ")));
    }
    Ok(msg)
}

pub fn remove_mcp() -> Result<String, String> {
    let targets = mcp_targets();
    if targets.is_empty() {
        return Ok("MCP entry not found".to_string());
    }
    let mut done: Vec<&str> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for t in &targets {
        match remove_from_file(&t.path, t.kind) {
            Ok(true) => done.push(t.label),
            Ok(false) => {}
            Err(e) => errors.push(e),
        }
    }
    if done.is_empty() && errors.is_empty() {
        return Ok("MCP entry not found".to_string());
    }
    if done.is_empty() {
        return Err(errors.join("; "));
    }
    let mut msg = format!("MCP removed from: {}", done.join(", "));
    if !errors.is_empty() {
        msg.push_str(&format!(" (hatalar: {})", errors.join("; ")));
    }
    Ok(msg)
}

// ---------------- CLI shim + kullanıcı PATH ----------------

fn cli_bin_dir(home: &Path) -> PathBuf {
    home.join(".local").join("bin")
}

fn cli_shim_path(home: &Path) -> PathBuf {
    cli_bin_dir(home).join("dialogue-clean.cmd")
}

fn install_cli_at(home: &Path, exe: &Path) -> Result<PathBuf, String> {
    let bin = cli_bin_dir(home);
    std::fs::create_dir_all(&bin)
        .map_err(|e| format!("{} oluşturulamadı: {}", bin.display(), e))?;
    let shim = bin.join("dialogue-clean.cmd");
    let content = format!("@echo off\r\n\"{}\" %*\r\n", exe.to_string_lossy());
    std::fs::write(&shim, content)
        .map_err(|e| format!("{} yazılamadı: {}", shim.display(), e))?;
    Ok(shim)
}

fn remove_cli_at(home: &Path) -> Result<bool, String> {
    let shim = cli_shim_path(home);
    if shim.exists() {
        std::fs::remove_file(&shim)
            .map_err(|e| format!("{} silinemedi: {}", shim.display(), e))?;
        Ok(true)
    } else {
        Ok(false)
    }
}

fn norm_path_entry(s: &str) -> String {
    let t = s.trim().trim_matches('"').replace('/', "\\");
    t.trim_end_matches('\\').to_lowercase()
}

fn ensure_path_entry(path_val: &str, entry: &Path) -> String {
    let want = norm_path_entry(&entry.to_string_lossy());
    for part in path_val.split(';') {
        if norm_path_entry(part) == want {
            return path_val.to_string();
        }
    }
    let e = entry.to_string_lossy().to_string();
    if path_val.trim().is_empty() {
        e
    } else if path_val.ends_with(';') {
        format!("{}{}", path_val, e)
    } else {
        format!("{};{}", path_val, e)
    }
}

fn remove_path_entry(path_val: &str, entry: &Path) -> String {
    let want = norm_path_entry(&entry.to_string_lossy());
    path_val
        .split(';')
        .filter(|part| !part.trim().is_empty() && norm_path_entry(part) != want)
        .collect::<Vec<_>>()
        .join(";")
}

#[cfg(windows)]
fn hidden_command(prog: &str, args: &[&str]) -> Command {
    let mut c = Command::new(prog);
    c.args(args);
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000);
    c
}

#[cfg(windows)]
fn read_user_path() -> String {
    let out = hidden_command("reg", &["query", r"HKCU\Environment", "/v", "Path"]).output();
    let Ok(out) = out else { return String::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        for ty in ["REG_EXPAND_SZ", "REG_SZ"] {
            if let Some(pos) = line.find(ty) {
                return line[pos + ty.len()..].trim().to_string();
            }
        }
    }
    String::new()
}

#[cfg(windows)]
fn write_user_path(value: &str) -> Result<(), String> {
    let status = if value.is_empty() {
        hidden_command("reg", &["delete", r"HKCU\Environment", "/v", "Path", "/f"]).status()
    } else {
        hidden_command(
            "reg",
            &["add", r"HKCU\Environment", "/v", "Path", "/t", "REG_EXPAND_SZ", "/d", value, "/f"],
        )
        .status()
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("kullanıcı PATH'i güncellenemedi (çıkış {})", s.code().unwrap_or(-1))),
        Err(e) => Err(format!("reg çalıştırılamadı: {}", e)),
    }
}

#[cfg(not(windows))]
fn read_user_path() -> String {
    String::new()
}

#[cfg(not(windows))]
fn write_user_path(_value: &str) -> Result<(), String> {
    Err("CLI kurulumu yalnızca Windows'ta destekleniyor".to_string())
}

#[cfg(windows)]
fn broadcast_env_change() {
    unsafe {
        extern "system" {
            fn SendMessageTimeoutW(
                hwnd: *mut std::ffi::c_void,
                msg: u32,
                wparam: usize,
                lparam: *const u16,
                flags: u32,
                timeout: u32,
                result: *mut usize,
            ) -> isize;
        }
        let wide: Vec<u16> = "Environment"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut res: usize = 0;
        SendMessageTimeoutW(
            -1isize as *mut std::ffi::c_void,
            0x001A, // WM_SETTINGCHANGE
            0,
            wide.as_ptr(),
            0x0002, // SMTO_ABORTIFHUNG
            5000,
            &mut res,
        );
    }
}

#[cfg(not(windows))]
fn broadcast_env_change() {}

pub fn install_cli() -> Result<String, String> {
    let home = home_dir().ok_or("kullanıcı klasörü bulunamadı")?;
    let exe = std::env::current_exe().map_err(|e| format!("exe yolu alınamadı: {}", e))?;
    let shim = install_cli_at(&home, &exe)?;
    let bin = cli_bin_dir(&home);
    let current = read_user_path();
    let updated = ensure_path_entry(&current, &bin);
    let mut msg = format!("CLI installed: {}", shim.display());
    if updated != current {
        write_user_path(&updated)?;
        broadcast_env_change();
        msg.push_str(" — PATH updated (open a new terminal)");
    }
    Ok(msg)
}

pub fn remove_cli() -> Result<String, String> {
    let home = home_dir().ok_or("kullanıcı klasörü bulunamadı")?;
    let removed = remove_cli_at(&home)?;
    let bin = cli_bin_dir(&home);
    let current = read_user_path();
    let updated = remove_path_entry(&current, &bin);
    if updated != current {
        write_user_path(&updated)?;
        broadcast_env_change();
    }
    if removed {
        Ok("CLI removed".to_string())
    } else {
        Ok("CLI installation not found".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_servers_insert_and_remove() {
        let dir = std::env::temp_dir().join(format!("dc-it-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude_desktop_config.json");
        std::fs::write(&path, json!({"other": 1}).to_string()).unwrap();
        let exe = Path::new(r"C:\dc\dialogue-clean.exe");
        install_into_file(&path, McpKind::McpServers, exe).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["other"], json!(1));
        assert_eq!(v["mcpServers"]["dialogue-clean"]["command"], json!(r"C:\dc\dialogue-clean.exe"));
        assert_eq!(v["mcpServers"]["dialogue-clean"]["args"], json!(["--mcp"]));
        assert!(remove_from_file(&path, McpKind::McpServers).unwrap());
        let v2: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(v2["mcpServers"].get("dialogue-clean").is_none());
        assert!(!remove_from_file(&path, McpKind::McpServers).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opencode_insert_and_remove() {
        let dir = std::env::temp_dir().join(format!("dc-it2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.json");
        let exe = Path::new(r"C:\dc\dialogue-clean.exe");
        install_into_file(&path, McpKind::OpenCode, exe).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["mcp"]["dialogue-clean"]["type"], json!("local"));
        assert_eq!(v["mcp"]["dialogue-clean"]["command"], json!([r"C:\dc\dialogue-clean.exe", "--mcp"]));
        assert!(remove_from_file(&path, McpKind::OpenCode).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_entry_ensure_and_remove() {
        let entry = Path::new(r"C:\Users\x\.local\bin");
        let p = ensure_path_entry(r"C:\Windows", entry);
        assert!(p.contains(r"C:\Users\x\.local\bin"));
        assert_eq!(ensure_path_entry(&p, entry), p);
        let q = remove_path_entry(&p, entry);
        assert_eq!(q, r"C:\Windows");
        let p2 = ensure_path_entry("", entry);
        assert_eq!(p2, r"C:\Users\x\.local\bin");
    }

    #[test]
    fn cli_shim_install_remove() {
        let home = std::env::temp_dir().join(format!("dc-it3-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let exe = Path::new(r"C:\dc\dialogue-clean.exe");
        let shim = install_cli_at(&home, exe).unwrap();
        let text = std::fs::read_to_string(&shim).unwrap();
        assert!(text.contains(r"C:\dc\dialogue-clean.exe"));
        assert!(remove_cli_at(&home).unwrap());
        assert!(!remove_cli_at(&home).unwrap());
        let _ = std::fs::remove_dir_all(&home);
    }
}
