# Dialogue Clean

Local speech-cleaning studio for noisy voice recordings — no uploads, everything runs on your own machine.

![Main interface](assets/main.png)

## Features

- **Three enhancement engines**
  - **DeepFilterNet 3** — deep noise suppression with post-filter (Rust CLI, 48 kHz)
  - **Resemble Enhance** — generative restoration & dereverberation (GPU); includes a word-safe denoise-only mode
  - **DPDFNet** — DeepFilterNet2 successor: strong cleaning with very high speech fidelity (ONNX, CPU)
- **9 ready presets** (light → full), color-coded by strength: green = light, yellow = medium, orange = Podcast, purple = full
- **In-waveform EQ** — drag the 5 colored curve points (60 Hz – 12 kHz) with live audio preview
- **Time range selection** — Shift-drag on the waveform to select a time range; plays/loops just that range and silences it during cleanup
- **Normalize (loudnorm)** with adjustable target (-20…-12 dB, default -16) and a green→red gradient slider
- **Loop playback**, custom player, spacebar play/pause, click/drag seeking
- **Turkish / English** interface (top-right toggle, choice is remembered)
- Fully offline after first model download

![Preset list](assets/presets.png)

## Quick start

**Windows:** double-click `start.bat`

**macOS / Linux:**
```bash
./start.sh
```

Then open http://127.0.0.1:8787

**Docker (any server):**
```bash
docker compose up -d --build
```

## Presets

| Preset | Engine | Strength |
|---|---|---|
| Light & Natural | DeepFilterNet | Light (atten 20 dB) |
| Podcast *(default)* | DeepFilterNet | Full |
| Deep Clean | DeepFilterNet | Maximum |
| Echo-Free | Resemble | Generative dereverb |
| General Enhancement | Resemble | Medium generative |
| Word-Safe | Resemble | Denoise-only, zero word distortion |
| Light & Clear | DPDFNet | Light (atten 12 dB) |
| Balanced & Clear | DPDFNet | Medium (atten 20 dB) |
| Pure & Clear | DPDFNet | Maximum |

## How it works

Drop an audio file onto the upload area, pick a preset, press **Clean Audio**, then listen and **Save** the result. Adjust the in-waveform EQ points any time — they are applied to the output and previewed live while playing.

Tips:
- **Word-Safe** is the best choice when every word matters (dictation, interviews).
- **Echo-Free** is the only preset that truly removes room reverb instead of just suppressing it.
- Shift-drag on the waveform to select a noisy passage — it loops for review and is silenced in the cleaned output.

![English interface](assets/english.png)

## Requirements

- Node.js ≥ 18
- FFmpeg
- Python 3.12 with `pip install -r requirements.txt` (PyTorch included; GPU build gives the best Resemble speed)
- DeepFilterNet binaries for Windows/macOS/Linux are bundled in `bin/`

Models download automatically on first use (Resemble Enhance, DPDFNet) and are cached locally.

## Privacy

Your audio never leaves your machine. All processing is local; the only network traffic is the one-time model downloads.

## License

MIT — Created by Gurkanerol © 2026
