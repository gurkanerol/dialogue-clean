//! MCP entegrasyonunun kurulumu ve kaldırılması.
//! Algılanan istemci yapılandırmalarına (Claude Desktop, Cursor,
//! Claude Code, OpenCode) `dialogue-clean --mcp` kaydı yazar/siler.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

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
}
