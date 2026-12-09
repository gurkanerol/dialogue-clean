import argparse
import os
import pathlib

import numpy as np
import soundfile as sf
from scipy import signal

import sys

# Project-local deepspeed stub (inference only; avoids site-packages dependency)
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "vendor"))

# Portability patch: resemble's CFM solver does float(scipy.optimize.fsolve(...))
# which fails on numpy>=2 for 1-element arrays. Wrap fsolve to return 0-d arrays.
try:
    import scipy.optimize as _so

    _orig_fsolve = _so.fsolve

    def _fsolve_wrap(*a, **k):
        return np.asarray(_orig_fsolve(*a, **k)).reshape(())

    _so.fsolve = _fsolve_wrap
except Exception:
    pass

# resemble-enhance model configs reference pathlib.PosixPath (Linux), which
# cannot be instantiated on Windows. Point it at WindowsPath before loading.
if os.name == 'nt':
    pathlib.PosixPath = pathlib.WindowsPath


def resample_to(x, sr_from, sr_to):
    if sr_from == sr_to:
        return x.astype(np.float32, copy=False)
    g = np.gcd(sr_from, sr_to)
    up = sr_to // g
    down = sr_from // g
    return signal.resample_poly(x, up, down).astype(np.float32)


def choose_device(torch):
    if os.environ.get('RESEMBLE_FORCE_CPU') == '1':
        return 'cpu'
    return 'cuda' if torch.cuda.is_available() else 'cpu'


def run_once(torch, fn, mode, dwav_np, sr, device, lambd, nfe, tau, solver):
    dwav = torch.from_numpy(np.ascontiguousarray(dwav_np.copy()))
    if mode == 'denoise':
        result, out_sr = fn(dwav, sr, device)
    else:
        result, out_sr = fn(dwav, sr, device, nfe=max(1, nfe), solver=solver, lambd=lambd, tau=tau)
    return np.asarray(result).squeeze().astype(np.float32), out_sr


def process_chunked(torch, fn, mode, audio, sr, device, lambd, nfe, tau, solver):
    # Long files: process in 45s chunks with 2s crossfade overlaps so GPU
    # memory stays bounded regardless of input length.
    chunk = 45 * sr
    overlap = 2 * sr
    if len(audio) <= chunk:
        return run_once(torch, fn, mode, audio, sr, device, lambd, nfe, tau, solver)

    parts = []
    starts = list(range(0, len(audio), chunk - overlap))
    for st in starts:
        seg = audio[st:st + chunk]
        out, out_sr = run_once(torch, fn, mode, seg, sr, device, lambd, nfe, tau, solver)
        if sr != out_sr:
            seg_len_out = int(round(len(seg) * out_sr / sr))
            out = resample_to(out, out_sr, sr)[:seg_len_out] if len(out) >= seg_len_out else resample_to(out, out_sr, sr)
        parts.append((st, out))

    total = len(audio)
    acc = np.zeros(total, dtype=np.float64)
    wsum = np.zeros(total, dtype=np.float64)
    for st, out in parts:
        n = min(len(out), total - st)
        if n <= 0:
            continue
        w = np.ones(n, dtype=np.float64)
        ov = min(overlap, n)
        if st > 0 and ov > 0:
            w[:ov] *= np.linspace(0, 1, ov)
        if st + n < total and ov > 0:
            w[-ov:] *= np.linspace(1, 0, ov)
        acc[st:st + n] += out[:n].astype(np.float64) * w
        wsum[st:st + n] += w
    wsum[wsum == 0] = 1.0
    return (acc / wsum).astype(np.float32), sr


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('input')
    ap.add_argument('output')
    ap.add_argument('--denoise-only', action='store_true')
    ap.add_argument('--lambd', type=float, default=0.5)
    ap.add_argument('--nfe', type=int, default=32)
    ap.add_argument('--tau', type=float, default=0.5,
                    help='Prior randomness: lower = closer to original voice, less wobble')
    ap.add_argument('--solver', default='midpoint', choices=['midpoint', 'euler', 'rk4'])
    args = ap.parse_args()

    import torch
    from resemble_enhance.enhancer.inference import denoise, enhance

    fn = denoise if args.denoise_only else enhance
    mode = 'denoise' if args.denoise_only else 'enhance'

    audio, sr = sf.read(args.input, dtype='float32')
    if audio.ndim > 1:
        audio = np.mean(audio, axis=1).astype(np.float32)
    n = len(audio)

    device = choose_device(torch)
    try:
        out, out_sr = process_chunked(torch, fn, mode, audio, sr, device, args.lambd, args.nfe, args.tau, args.solver)
    except RuntimeError:
        # GPU OOM etc.: free GPU memory and fall back to CPU (slow but safe).
        if device != 'cpu' and torch.cuda.is_available():
            torch.cuda.empty_cache()
        out, out_sr = process_chunked(torch, fn, mode, audio, sr, 'cpu', args.lambd, args.nfe, args.tau, args.solver)

    # Resemble models work at 44.1 kHz; bring output back to input sample rate.
    if out_sr != sr:
        out = resample_to(out, out_sr, sr)

    # Length align with input.
    if len(out) > n:
        out = out[:n]
    elif len(out) < n:
        out = np.pad(out, (0, n - len(out)))

    peak = float(np.max(np.abs(out))) if out.size else 1.0
    if peak > 1.0:
        out = out / peak * 0.999

    sf.write(args.output, out, sr)
    print('OK device=' + device)


if __name__ == '__main__':
    main()
