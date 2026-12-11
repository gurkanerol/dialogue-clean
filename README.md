# Dialogue Clean

Local speech-cleaning studio for noisy voice recordings — everything runs on your own machine, audio is never uploaded.

![Main interface](assets/app.png)

Dialogue Clean is a native Windows desktop app (Rust + egui) distributed as a single executable. An earlier browser version is kept in this repository (`public/`, `server.mjs`, `start.bat` / `start.sh`, Docker files) and still works; the native app is the current version.

## Download & run (Windows)

1. Download `dialogue-clean-windows.zip` from the [v1.0.0 release](https://github.com/gurkanerol/dialogue-clean/releases/tag/v1.0.0).
2. Extract it and run `dialogue-clean.exe`. No installation needed.

- **DeepFilterNet presets work out of the box** — the engine binary is embedded in the exe.
- **Resemble Enhance / DPDFNet presets** additionally need a system **Python 3.12** with the packages from `requirements.txt`:
  ```bash
  pip install -r requirements.txt
  ```
  (For GPU-accelerated Resemble, install the matching CUDA build of PyTorch first — see the comments at the top of `requirements.txt`. Models download automatically on first use and are cached locally.)

## Workflow

1. **Load audio** — click the dropzone or drag & drop a file (mp3, wav, flac, ogg, …; maximum 200 MB).
2. **Pick a preset** — custom preset box at the top; the chevrons cycle presets, the popup lists all 9 with tier color dots and the engine name on every row.
3. **Clean Audio** — processes the whole file and switches to the Clean Output tab.
4. **Preview** — quickly hears a short part with the current preset/settings (below) without processing the whole file.
5. **Save** — after Clean Audio (and after Preview, via *Save Preview*). The first save asks for a folder; that folder is remembered. Existing files are **never overwritten** — a ` (1)`, ` (2)`, … suffix is added automatically. The adjacent `…` button picks a different location. Output is always **WAV (48 kHz, mono, PCM16)**.

## Engines & presets

All processing is local. Three engines, nine presets grouped by engine. Tier colors: light = green, medium = yellow, Podcast = orange, full = purple.

| Preset | Engine | Tier | What it does / best for |
|---|---|---|---|
| Light & Natural | DeepFilterNet | Light | atten ≤ 20 dB + post-filter: balanced, natural cleanup, low artifact risk |
| Podcast *(default)* | DeepFilterNet | Podcast | full attenuation + post-filter + 80 Hz highpass: strong cleanup, pauses almost silent |
| Deep Clean | DeepFilterNet | Full | unlimited attenuation + strongest post-filter: very noisy recordings (slight muffling risk) |
| Echo-Free | Resemble Enhance | Light | λ 0.9 + τ 0.05 + 64 steps: strong generative dereverb; highest word-distortion risk |
| General Enhancement | Resemble Enhance | Medium | λ 0.4 + τ 0.05 + 64 steps + 35% dry blend: improvement with least word distortion |
| Word-Safe | Resemble Enhance | Full | generative synthesis off; pure denoiser + pause gate: words preserved, backgrounds suppressed |
| Light & Clear | DPDFNet | Light | atten ≤ 12 dB: highest speech fidelity, natural cleanup |
| Balanced & Clear | DPDFNet | Medium | atten ≤ 20 dB: balanced noise reduction, speech intact |
| Pure & Clear | DPDFNet | Full | unlimited attenuation: pauses almost silent, speech fidelity still high |

Notes:

- The Settings Summary tab always shows the active engine, so you can see which motor a preset uses.
- Presets within one engine can be subtle on some recordings (e.g. attenuation ceilings only matter when the required suppression exceeds them); switching engines makes a clearer difference, especially in pauses and noisy passages.

## Preview

- **Preview** processes a short segment with exactly the same preset and settings as Clean Audio, using the same engine path for all three engines.
  - With a range selected: that range (capped at 30 s).
  - Without: a 12 s window around the playhead.
- When finished, the app switches to the **Settings Summary** tab, shows the preview waveform there (selected range highlighted full-width), and plays it.
- The preview **persists across tab switches** (Input → Settings Summary → Clean Output) and resumes at the same position; it is cleared by loading a new file, running Clean Audio, editing the output, or resetting.
- **Save Preview** appears under the Preview button while a preview exists and saves the processed segment (with the same remembered-folder / no-overwrite rules). EQ or boost changes made after the preview are baked into the saved preview file.

## Waveform, EQ & playback

- **Seek** by clicking/dragging the waveform or the player slider (forward and backward, playing or paused). **Space** toggles play/pause anywhere.
- **Loop** button loops the whole file. A selected range loops on its own during playback.
- **Range selection**: Shift+drag or right-drag on the waveform. A plain click clears the range (web parity). The range is used for preview, looping and editing — **Clean Audio always cleans the whole file**; the selection is not muted or cut out.
- **Zoom**: mouse wheel (cursor-centered), pinch, `Ctrl` `+`/`-`/`0`. Pan with Shift+wheel or horizontal scroll. While zoomed, a view slider sits inside the waveform (waveform size never changes) and the view follows the playhead during playback.
- **5-band EQ** (60 Hz, 250 Hz, 1 kHz, 4 kHz, 12 kHz): drag the colored points on the waveform. The spline ends at the first/last points (no flat extensions to the edges). EQ is audible live during playback on the Input and Output tabs, is baked into Clean Audio output, and post-clean EQ tweaks are applied as a delta when saving — no need to re-run the engine.
- **Boost slider** (`+`, −10…+18 dB, default 0 dB): manual level. It is audible live, visibly scales the waveform peaks, and is applied to the saved file with a soft peak limiter (−1.5 dBTP). Automatic loudness normalization is **off** — boosting is left to you.

## Editing (keyboard only, by design)

Input and Clean Output can be edited independently; edits on one side are not shown on the other, and an edited output can be saved directly.

| Shortcut | Action |
|---|---|
| `Ctrl+C` | Copy selected range |
| `Ctrl+X` | Cut selected range (silence in the edit buffer) |
| `Ctrl+V` | Paste (insert) clipboard at playhead |
| `Shift+Ctrl+V` | Paste (mix) over the audio |
| `Ctrl+A` | Select all |
| `Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` | Undo / redo (including EQ changes) |

## Tabs & window

- **Input Signal** (green) — original / edited input waveform.
- **Clean Output** (orange) — cleaned output waveform (or the preview segment while a preview is shown).
- **Settings Summary** (blue) — engine, noise, low cut, volume, boost, file name, plus the preview waveform when a preview exists.
- Fixed-size 1242×735 window with a custom titlebar: drag the titlebar area to move it; resizing and maximizing are disabled.
- Single-instance: launching again while the app is running exits immediately (lock file `%TEMP%\dialogue-clean.lock`).
- Reset button (top-right of the titlebar) restores the first-open state: default preset (Podcast), flat EQ, no selection/file/volume changes cleared.
- The interface is English. No console windows appear; engine subprocesses run hidden.

## Web version (kept in repo)

The original browser version lives in `public/index.html` with the Node server in `server.mjs`:

- Windows: double-click `start.bat` · macOS/Linux: `./start.sh` · Docker: `docker compose up -d --build`
- Then open http://127.0.0.1:8787
- Requirements: Node.js ≥ 18, FFmpeg, Python 3.12 with `requirements.txt`

The native app replicates this design and behavior; new work happens on the native app.

## Building from source

Requirements: Rust (stable).

```bash
cargo build --release
```

The resulting exe (`target/release/dialogue-clean.exe`, ~40 MB) is already a single-file app: the DeepFilterNet binary for the Windows build is embedded (`bin/deep-filter.exe`), and the Resemble/DPDFNet Python scripts plus the `vendor/deepspeed` stub are embedded and written to temp at runtime.

Per-platform DeepFilterNet binaries are kept in `bin/` (`deep-filter.exe`, `deep-filter-macos-arm64`, `deep-filter-linux-x64` embedded per target OS; macOS x64 / Linux arm64 usable as external `bin/` files) so macOS and Linux builds can be produced from the same source. The Windows build is the tested/packaged one.

Packaging the Windows release:

```powershell
Copy-Item target\release\dialogue-clean.exe 'dist\dialogue-clean\dialogue-clean.exe' -Force
Compress-Archive -Path 'dist\dialogue-clean\dialogue-clean.exe' -DestinationPath 'dist\dialogue-clean-windows.zip' -CompressionLevel Optimal -Force
```

Optional Authenticode signing: `scripts/sign.ps1` (expects the `SIGN_THUMBPRINT` environment variable; re-creates the zip after signing).

Run the test suite (engine tests + EQ unit test):

```bash
cargo test --release
```

## Headless mode: CLI & MCP

The same exe works without opening the GUI. Headless modes skip the single-instance guard and share the exact engine core with the GUI. The side panel's **INTEGRATIONS** buttons (**MCP Install / MCP Remove**, **CLI Install / CLI Remove**) set this up in one click: MCP registers `dialogue-clean --mcp` into detected client configs (Claude Desktop, Cursor, Claude Code, OpenCode); CLI creates a `dialogue-clean` shim in `%USERPROFILE%\.local\bin` and adds that folder to your user PATH.

### CLI

```powershell
.\dialogue-clean.exe presets --json
.\dialogue-clean.exe clean ses.mp3 --preset df_voice_clean --boost 6 --json
.\dialogue-clean.exe clean ses.mp3 --preset "Word-Safe" --eq "0,3,0,-2,2" -o temiz.wav
.\dialogue-clean.exe --help
```

`clean` options: `--preset <id|name>`, `--eq "g1,g2,g3,g4,g5"` (60/250/1k/4k/12k dB), `--boost <dB>` (−10…+18), `-o/--output <path>`, `--overwrite` (default: auto-suffix, never overwrite), `--json`. Exit code 0 on success, 1 on error.

### MCP server (for AI agents)

Run the exe with `--mcp` and register it as an MCP stdio server in your agent client, e.g.:

```json
{
  "mcpServers": {
    "dialogue-clean": {
      "command": "C:\\path\\to\\dialogue-clean.exe",
      "args": ["--mcp"]
    }
  }
}
```

Tools:

- `clean_audio` — clean a file by path: `input_path` (required), `preset` (id or name, default Podcast), `output_path` (default: `<input>-clean.wav` next to the input), `overwrite`, `boost_db`, `eq` (5 gains). Returns the output path, preset, engine, duration and size.
- `clean_batch` — clean many files in one call: `input_paths` (array, max 100), `preset`, `output_dir`, `overwrite`, `boost_db`, `eq`. Returns per-file results with success/failure counts (chunk long batches into ~20 files per call).
- `list_presets` — all 9 presets with ids, engines and tiers.
- `health` — engine availability (embedded DeepFilterNet, Python for Resemble/DPDFNet).
- `list_models` — the models it connects to (DeepFilterNet 3, Resemble Enhance, DPDFNet) with availability, requirements and the presets using each.

## Project structure

```
src/
  main.rs      app startup, fonts, fixed-size undecorated window, single-instance guard, window icon
  ui.rs        entire interface: titlebar, tabs, preset popup, dropzone, waveform/EQ/range/zoom,
               player, side panel (Clean Audio / Preview / Save), editing shortcuts, save flow
  engine.rs    ffmpeg-free engine core: decode/resample, embedded DeepFilterNet extraction,
               embedded Python sidecars, Rust post-DSP (filters, EQ bake, gate, limiter), EQ delta & boost at save
  audio.rs     rodio player (seek with reload fallback, loop detection), live biquad EQ chain, waveform peaks
  headless.rs  CLI (`clean`, `presets`) and MCP stdio server (`--mcp`) sharing the engine core
  presets.rs   the 9 preset definitions and tiers
  i18n.rs      Turkish strings behind t() (UI is forced to English)
denoise_resemble.py / denoise_dpdfnet.py   Python engine sidecars (embedded into the exe)
vendor/deepspeed/                          tiny deepspeed stub used by the Resemble sidecar
bin/                                       DeepFilterNet binaries (embedded per platform)
public/index.html                          web version UI (kept)
server.mjs                                 web version server (kept)
assets/                                  app icon + screenshots
scripts/                                 icon generator, Authenticode signing helper
```

## Troubleshooting

- **Resemble/DPDFNet preset fails** — those engines need system Python 3.12. Install `requirements.txt` (see Download & run).
- **Double-clicking the exe does nothing** — an instance is already running (single-instance guard). Check the taskbar, or delete `%TEMP%\dialogue-clean.lock` if a previous run crashed.
- **A passage is silent in the output** — you explicitly cut it with `Ctrl+X` in the edit buffer. Undo with `Ctrl+Z` or re-clean from the Input side.
- **File too large / empty** — inputs over 200 MB are rejected.

## Privacy

Your audio never leaves your machine. All decoding, enhancement and saving is local; the only network traffic is the one-time model downloads for the Resemble/DPDFNet engines on first use.

## License

MIT — Created by Gurkanerol © 2026
