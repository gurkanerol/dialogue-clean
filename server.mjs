import http from 'http';
import fs from 'fs';
import path from 'path';
import { spawn } from 'child_process';
import { randomUUID } from 'crypto';
import { fileURLToPath } from 'url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const PORT = process.env.PORT ? Number(process.env.PORT) : 8787;
function firstExisting(candidates, fallback) {
  for (const c of candidates) if (c && fs.existsSync(c)) return c;
  return fallback;
}
const FFMPEG = process.env.FFMPEG || firstExisting([
  String.raw`C:\Program Files\ffmpeg\bin\ffmpeg.exe`,
  String.raw`C:\Users\gurkanerol\AppData\Local\Microsoft\WinGet\Packages\Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe\ffmpeg-9.1-full_build\bin\ffmpeg.exe`,
], 'ffmpeg');
const PYTHON = process.env.PYTHON || firstExisting([
  String.raw`C:\Users\gurkanerol\AppData\Local\Programs\Python\Python312\python.exe`,
  String.raw`C:\Python312\python.exe`,
], 'python');
function defaultDfBin() {
  const plat = process.platform, arch = process.arch;
  if (plat === 'win32') return path.join(__dirname, 'bin', 'deep-filter.exe');
  if (plat === 'darwin') return path.join(__dirname, 'bin', arch === 'arm64' ? 'deep-filter-macos-arm64' : 'deep-filter-macos-x64');
  return path.join(__dirname, 'bin', arch === 'arm64' ? 'deep-filter-linux-arm64' : 'deep-filter-linux-x64');
}
const DF_BIN = process.env.DF_BIN || defaultDfBin();
if (process.platform !== 'win32') {
  try { if (fs.existsSync(DF_BIN)) fs.chmodSync(DF_BIN, 0o755); } catch {}
}
const RESEMBLE_SCRIPT = path.join(__dirname, 'denoise_resemble.py');
const DPDFNET_SCRIPT = path.join(__dirname, 'denoise_dpdfnet.py');
const TMP = path.join(__dirname, 'tmp');
fs.mkdirSync(TMP, { recursive: true });

const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8' };
function send(res, code, body, headers = {}) { res.writeHead(code, { 'X-Content-Type-Options': 'nosniff', ...headers }); res.end(body); }
function safeName(name = 'audio') { return path.basename(name).replace(/[^a-zA-Z0-9._-]+/g, '_') || 'audio'; }
function num(v, def) { const n = Number(v); return Number.isFinite(n) ? n : def; }
function clamp(v,min,max){ return Math.max(min, Math.min(max, v)); }

function run(cmd, args) {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args, { windowsHide: true });
    let err = '';
    p.stderr.on('data', d => { err += d.toString(); if (err.length > 16000) err = err.slice(-16000); });
    p.stdout.on('data', d => { err += d.toString(); if (err.length > 16000) err = err.slice(-16000); });
    p.on('error', reject);
    p.on('close', code => { if (code === 0) resolve(err); else reject(new Error(`${path.basename(cmd)} çıkış kodu ${code}\n${err}`)); });
  });
}

const EQ_FREQS = [60, 250, 1000, 4000, 12000];
function eqFilters(gains) {
  const out = [];
  (gains || []).forEach((g, i) => {
    const v = clamp(num(g, 0), -12, 12);
    if (Math.abs(v) > 0.01 && EQ_FREQS[i]) out.push(`equalizer=f=${EQ_FREQS[i]}:width_type=o:width=1:g=${v}`);
  });
  return out;
}

function loudnormFilter(i) {
  return `loudnorm=I=${clamp(num(i, -16), -24, -8)}:TP=-1.5:LRA=11`;
}

async function ensureWavInput(inPath, wavPath) {
  await run(FFMPEG, ['-y','-i', inPath, '-ac','1','-ar','48000','-c:a','pcm_s16le', wavPath]);
}

async function postProcessToOut(inWav, outPath, { highpass, lowpass, normalize, loudnormI, eqGains, muteA, muteB, gateDb, gateRatio, format, mix, originalWav, outputGain }) {
  // if mix < 1, blend originalWav and inWav
  const hp = num(highpass, 0), lp = num(lowpass, 0);
  const m = clamp(num(mix, 1), 0, 1);
  const gain = clamp(num(outputGain, 1), 0, 2);
  const post = [];
  if (hp > 0) post.push(`highpass=f=${Math.round(hp)}`);
  if (lp > 0) post.push(`lowpass=f=${Math.round(lp)}`);
  post.push(...eqFilters(eqGains));
  if (muteB > muteA && muteA >= 0) post.push(`volume=0:enable='between(t\\,${muteA}\\,${muteB})'`);
  if (gateDb < 0) post.push(`agate=threshold=${gateDb}dB:ratio=${gateRatio}:attack=5:release=150`);
  // normalize first, then user gain trim (so "Ses" still works when normalize is on)
  if (normalize) post.push(loudnormFilter(loudnormI));
  if (Math.abs(gain - 1) > 0.001) post.push(`volume=${gain.toFixed(3)}`);
  const args = ['-y'];
  if (originalWav && m < 0.999) {
    args.push('-i', originalWav, '-i', inWav);
    let filter = `[0:a][1:a]amix=inputs=2:weights=${(1-m).toFixed(4)} ${(m).toFixed(4)}:duration=first:normalize=0`;
    if (post.length) filter += ',' + post.join(',');
    args.push('-filter_complex', filter);
  } else {
    args.push('-i', inWav);
    if (post.length) args.push('-af', post.join(','));
  }
  if (format === 'mp3') args.push('-c:a','libmp3lame','-b:a','192k');
  else args.push('-c:a','pcm_s16le');
  args.push(outPath);
  await run(FFMPEG, args);
}

async function handleEnhance(req, res) {
  const url = new URL(req.url, `http://${req.headers.host}`);
  const engine = (url.searchParams.get('engine') || 'deepfilternet').toLowerCase();
  const mix = clamp(num(url.searchParams.get('mix'), 0.85), 0, 1);
  let highpass = num(url.searchParams.get('highpass'), 0);
  let lowpass = num(url.searchParams.get('lowpass'), 0);
  if (url.searchParams.get('highpass') === '1') highpass = 80;
  if (url.searchParams.get('lowpass') === '1') lowpass = 12000;
  const normalize = url.searchParams.get('normalize') === '1';
  const loudnormI = clamp(num(url.searchParams.get('loudnorm_i'), -16), -24, -8);
  const eqGains = String(url.searchParams.get('eq_gains') || '').split(',').map(v => clamp(num(v, 0), -12, 12));
  const muteA = Math.max(0, num(url.searchParams.get('mute_a'), -1));
  const muteB = Math.max(0, num(url.searchParams.get('mute_b'), -1));
  const gateDb = clamp(num(url.searchParams.get('gate'), 0), -60, 0); // 0 = kapı kapalı, negatif = eşik dB
  const gateRatio = clamp(num(url.searchParams.get('gate_ratio'), 6), 1, 20);
  const format = (url.searchParams.get('format') || 'wav').toLowerCase() === 'mp3' ? 'mp3' : 'wav';
  const dfPostFilter = url.searchParams.get('df_postfilter') === '1';
  const dfAtten = clamp(num(url.searchParams.get('df_atten'), 100), 0, 100);
  const dfBeta = clamp(num(url.searchParams.get('df_beta'), 0.02), 0, 0.1);
  const resembleDenoiseOnly = url.searchParams.get('resemble_denoise_only') === '1';
  const resembleLambd = clamp(num(url.searchParams.get('resemble_lambd'), 0.5), 0, 1);
  const resembleNfe = Math.round(clamp(num(url.searchParams.get('resemble_nfe'), 32), 1, 64));
  const resembleTau = clamp(num(url.searchParams.get('resemble_tau'), 0.5), 0, 1);
  const dpdfAttn = clamp(num(url.searchParams.get('dpdfnet_attn'), -1), -1, 100); // -1/0 = sınırsız
  const outputGain = clamp(num(url.searchParams.get('output_gain'), 1), 0, 2);

  const inputName = safeName(req.headers['x-filename'] || `input.${format}`);
  const id = randomUUID();
  const inExt = path.extname(inputName) || '.bin';
  const inPath = path.join(TMP, `${id}-in${inExt}`);
  const workWav = path.join(TMP, `${id}-work.wav`);
  const cleanedWav = path.join(TMP, `${id}-clean.wav`);
  const outPath = path.join(TMP, `${id}-out.${format}`);
  const dfOutDir = path.join(TMP, `${id}-dfout`);

  const chunks = [];
  let size = 0;
  const limit = 200 * 1024 * 1024;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > limit) { send(res, 413, 'Dosya çok büyük (max 200MB)'); return; }
    chunks.push(chunk);
  }
  const buf = Buffer.concat(chunks);
  if (!buf.length) { send(res, 400, 'Boş dosya'); return; }
  fs.mkdirSync(TMP, { recursive: true });
  fs.writeFileSync(inPath, buf);

  try {
    if (engine === 'deepfilternet') {
      if (!fs.existsSync(DF_BIN)) throw new Error('DeepFilterNet bulunamadı: ' + DF_BIN);
      fs.mkdirSync(dfOutDir, { recursive: true });
      await ensureWavInput(inPath, workWav);
      const args = ['-o', dfOutDir, '-D', '-a', String(dfAtten)];
      if (dfPostFilter) args.push('--pf', '--pf-beta', String(dfBeta));
      args.push(workWav);
      await run(DF_BIN, args);
      // find output file
      const outs = fs.readdirSync(dfOutDir).filter(f => f.toLowerCase().endsWith('.wav'));
      if (!outs.length) throw new Error('DeepFilterNet çıktı üretmedi');
      const dfOut = path.join(dfOutDir, outs[0]);
      await postProcessToOut(dfOut, outPath, { highpass, lowpass, normalize, loudnormI, eqGains, muteA, muteB, gateDb, gateRatio, format, mix, originalWav: workWav, outputGain });
    } else if (engine === 'dpdfnet') {
      if (!fs.existsSync(PYTHON)) throw new Error('Python bulunamadı: ' + PYTHON);
      if (!fs.existsSync(DPDFNET_SCRIPT)) throw new Error('DPDFNet script bulunamadı: ' + DPDFNET_SCRIPT);
      await ensureWavInput(inPath, workWav);
      await run(PYTHON, [DPDFNET_SCRIPT, workWav, cleanedWav, '--attn-limit-db', String(dpdfAttn)]);
      await postProcessToOut(cleanedWav, outPath, { highpass, lowpass, normalize, loudnormI, eqGains, muteA, muteB, gateDb, gateRatio, format, mix, originalWav: workWav, outputGain });
    } else if (engine === 'resemble') {
      if (!fs.existsSync(PYTHON)) throw new Error('Python bulunamadı: ' + PYTHON);
      if (!fs.existsSync(RESEMBLE_SCRIPT)) throw new Error('Resemble script bulunamadı: ' + RESEMBLE_SCRIPT);
      await ensureWavInput(inPath, workWav);
      const rArgs = [RESEMBLE_SCRIPT, workWav, cleanedWav, '--lambd', String(resembleLambd), '--nfe', String(resembleNfe), '--tau', String(resembleTau)];
      if (resembleDenoiseOnly) rArgs.push('--denoise-only');
      await run(PYTHON, rArgs);
      await postProcessToOut(cleanedWav, outPath, { highpass, lowpass, normalize, loudnormI, eqGains, muteA, muteB, gateDb, gateRatio, format, mix, originalWav: workWav, outputGain });
    } else {
      throw new Error('Bilinmeyen motor: ' + engine);
    }

    const out = fs.readFileSync(outPath);
    const base = path.basename(inputName, path.extname(inputName)) || 'audio';
    res.writeHead(200, {
      'Content-Type': format === 'mp3' ? 'audio/mpeg' : 'audio/wav',
      'Content-Disposition': `attachment; filename="${base}-clean.${format}"`,
      'Content-Length': out.length,
      'Cache-Control': 'no-store',
    });
    res.end(out);
  } catch (e) {
    send(res, 500, String(e.message || e), { 'Content-Type': 'text/plain; charset=utf-8' });
  } finally {
    for (const p of [inPath, workWav, cleanedWav, outPath]) { try { fs.unlinkSync(p); } catch {} }
    try { if (fs.existsSync(dfOutDir)) fs.rmSync(dfOutDir, { recursive: true, force: true }); } catch {}
  }
}

const server = http.createServer(async (req, res) => {
  try {
    const url = new URL(req.url, `http://${req.headers.host}`);
    if (req.method === 'GET' && (url.pathname === '/' || url.pathname === '/index.html')) {
      const html = fs.readFileSync(path.join(__dirname, 'public', 'index.html'));
      return send(res, 200, html, { 'Content-Type': MIME['.html'] });
    }
    if (req.method === 'GET' && url.pathname === '/health') {
      const hasFfmpeg = fs.existsSync(FFMPEG);
      const hasPython = fs.existsSync(PYTHON);
      const hasDF = fs.existsSync(DF_BIN);
      const hasResemble = fs.existsSync(RESEMBLE_SCRIPT);
      const hasDPDFNet = fs.existsSync(DPDFNET_SCRIPT);
      return send(res, 200, JSON.stringify({ ok: hasFfmpeg && hasDF, hasFfmpeg, hasPython, hasDF, hasResemble, hasDPDFNet, ffmpeg: FFMPEG, python: PYTHON, deepFilter: DF_BIN, resemble: RESEMBLE_SCRIPT, dpdfnet: DPDFNET_SCRIPT }), { 'Content-Type': 'application/json; charset=utf-8' });
    }
    if (req.method === 'POST' && url.pathname === '/enhance') {
      return await handleEnhance(req, res);
    }
    return send(res, 404, 'Bulunamadı');
  } catch (e) {
    return send(res, 500, String(e.message || e));
  }
});

server.listen(PORT, '127.0.0.1', () => {
  console.log(`Dialogue Clean çalışıyor: http://127.0.0.1:${PORT}`);
  console.log(`FFmpeg: ${FFMPEG}`);
  console.log(`Python: ${PYTHON}`);
  console.log(`DeepFilterNet: ${DF_BIN}`);
});
