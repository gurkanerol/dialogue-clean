use rodio::{Decoder, MixerDeviceSink, Player as RodioPlayer, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct BandState {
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

impl BandState {
    fn process(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y as f32
    }
}

fn biquad_coeffs(kind: u8, freq: f64, gain_db: f64, q: f64, sr: f64) -> (f64, f64, f64, f64, f64) {
    // RBJ biquad: kind 0=lowshelf, 1=peaking, 2=highshelf (web WebAudio ile aynı)
    let a = 10f64.powf(gain_db / 40.0);
    let w0 = 2.0 * std::f64::consts::PI * freq / sr;
    let cosw = w0.cos();
    let alpha = w0.sin() / (2.0 * q);
    let (b0, b1, b2, a0, a1, a2) = match kind {
        0 => {
            let sq = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) - (a - 1.0) * cosw + sq),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cosw),
                a * ((a + 1.0) - (a - 1.0) * cosw - sq),
                (a + 1.0) + (a - 1.0) * cosw + sq,
                -2.0 * ((a - 1.0) + (a + 1.0) * cosw),
                (a + 1.0) + (a - 1.0) * cosw - sq,
            )
        }
        2 => {
            let sq = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) + (a - 1.0) * cosw + sq),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cosw),
                a * ((a + 1.0) + (a - 1.0) * cosw - sq),
                (a + 1.0) - (a - 1.0) * cosw + sq,
                2.0 * ((a - 1.0) - (a + 1.0) * cosw),
                (a + 1.0) - (a - 1.0) * cosw - sq,
            )
        }
        _ => (
            1.0 + alpha * a,
            -2.0 * cosw,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cosw,
            1.0 - alpha / a,
        ),
    };
    (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0)
}

struct EqSource<S> {
    inner: S,
    states: Vec<Vec<BandState>>,
    chan: usize,
}

impl<S: Source> EqSource<S> {
    fn new(inner: S, gains: &[f64; 5], enabled: bool) -> Self {
        let sr = inner.sample_rate().get() as f64;
        let chans = inner.channels().get() as usize;
        let freqs = [60.0, 250.0, 1000.0, 4000.0, 12000.0];
        let kinds = [0u8, 1, 1, 1, 2];
        let mut states = Vec::new();
        for _ in 0..chans {
            let mut bands = Vec::new();
            for i in 0..5 {
                let g = if enabled { gains[i] } else { 0.0 };
                let (b0, b1, b2, a1, a2) = biquad_coeffs(kinds[i], freqs[i], g, 0.9, sr);
                bands.push(BandState {
                    b0,
                    b1,
                    b2,
                    a1,
                    a2,
                    x1: 0.0,
                    x2: 0.0,
                    y1: 0.0,
                    y2: 0.0,
                });
            }
            states.push(bands);
        }
        Self {
            inner,
            states,
            chan: 0,
        }
    }
}

impl<S: Source> Iterator for EqSource<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let x = self.inner.next()?;
        let ch = self.chan % self.states.len();
        self.chan = (self.chan + 1) % self.states.len();
        let mut y = x;
        for st in &mut self.states[ch] {
            y = st.process(y);
        }
        Some(y)
    }
}

impl<S: Source> Source for EqSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> std::num::NonZero<u16> {
        self.inner.channels()
    }
    fn sample_rate(&self) -> std::num::NonZero<u32> {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

pub struct Player {
    handle: Option<MixerDeviceSink>,
    sink: Option<RodioPlayer>,
    path: Option<PathBuf>,
    data: Option<std::sync::Arc<Vec<u8>>>,
    pending_reload: Option<f64>,
    ended: bool,
    pos_offset: f64,
    eq_gains: [f64; 5],
    eq_enabled: bool,
    pub duration: f64,
    pub position: f64,
    pub playing: bool,
    pub loop_range: bool,
    pub volume: f64,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    pub fn new() -> Self {
        Self {
            handle: None,
            sink: None,
            path: None,
            data: None,
            pending_reload: None,
            ended: false,
            pos_offset: 0.0,
            eq_gains: [0.0; 5],
            eq_enabled: false,
            duration: 0.0,
            position: 0.0,
            playing: false,
            loop_range: false,
            volume: 1.0,
        }
    }

    fn ensure_handle(&mut self) -> Result<(), String> {
        if self.handle.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(h) => self.handle = Some(h),
                Err(e) => return Err(format!("ses cihazı açılamadı: {}", e)),
            }
        }
        Ok(())
    }

    pub fn load(&mut self, path: &Path) -> Result<(), String> {
        self.load_at(path, 0.0)
    }

    pub fn set_eq(&mut self, gains: [f64; 5], enabled: bool) {
        self.eq_gains = gains;
        self.eq_enabled = enabled;
    }

    pub fn reload_current(&mut self) {
        let pos = self.position;
        self.reload_from(pos);
    }

    fn wrap_eq<S: Source>(&self, src: S) -> EqSource<S> {
        EqSource::new(src, &self.eq_gains, self.eq_enabled)
    }

    fn load_at(&mut self, path: &Path, pos: f64) -> Result<(), String> {
        self.ensure_handle()?;
        self.stop_internal();
        let file = File::open(path).map_err(|e| e.to_string())?;
        let reader = BufReader::new(file);
        let decoder = Decoder::new(reader).map_err(|e| e.to_string())?;
        self.duration = decoder
            .total_duration()
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let handle = self.handle.as_ref().unwrap();
        let sink = RodioPlayer::connect_new(&handle.mixer());
        sink.set_volume(self.volume as f32);
        if pos > 0.05 {
            sink.append(self.wrap_eq(decoder.skip_duration(Duration::from_secs_f64(pos))));
        } else {
            sink.append(self.wrap_eq(decoder));
        }
        sink.pause();
        self.sink = Some(sink);
        self.path = Some(path.to_path_buf());
        self.data = None;
        // skip_duration ile atlanan kısım get_pos'a yansımaz; ofsetle telafi et
        self.pos_offset = if pos > 0.05 { pos } else { 0.0 };
        self.position = pos.clamp(0.0, self.duration.max(0.0));
        self.playing = false;
        self.pending_reload = None;
        self.ended = false;
        Ok(())
    }

    pub fn load_bytes(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.load_bytes_at(std::sync::Arc::new(bytes), 0.0)
    }

    pub fn load_bytes_at(
        &mut self,
        bytes: std::sync::Arc<Vec<u8>>,
        pos: f64,
    ) -> Result<(), String> {
        self.ensure_handle()?;
        self.stop_internal();
        let reader = std::io::Cursor::new((*bytes).clone());
        let decoder = Decoder::new(reader).map_err(|e| e.to_string())?;
        self.duration = decoder
            .total_duration()
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let handle = self.handle.as_ref().unwrap();
        let sink = RodioPlayer::connect_new(&handle.mixer());
        sink.set_volume(self.volume as f32);
        if pos > 0.05 {
            sink.append(self.wrap_eq(decoder.skip_duration(Duration::from_secs_f64(pos))));
        } else {
            sink.append(self.wrap_eq(decoder));
        }
        sink.pause();
        self.sink = Some(sink);
        self.data = Some(bytes);
        self.path = None;
        self.pos_offset = if pos > 0.05 { pos } else { 0.0 };
        self.position = pos.clamp(0.0, self.duration.max(0.0));
        self.playing = false;
        self.pending_reload = None;
        self.ended = false;
        Ok(())
    }

    fn stop_internal(&mut self) {
        if let Some(s) = self.sink.take() {
            s.stop();
        }
        self.playing = false;
    }

    pub fn play(&mut self) {
        self.ensure_handle().ok();
        if let Some(t) = self.pending_reload.take() {
            // Başarısız seek'in telafisi: hedefe yükleyip oradan başlat
            self.reload_from(t);
            if let Some(s) = &self.sink {
                s.play();
                self.playing = true;
            }
            return;
        }
        let at_end = self.ended
            || (self.duration > 0.0 && self.position >= self.duration - 0.2)
            || self.sink.as_ref().map_or(false, |s| s.empty());
        if at_end {
            // Web <audio>: bitişte play() başa döner. Decoder tükenmiştir; baştan yükle.
            if self.data.is_some() {
                self.reload_from(0.0);
            } else if let Some(p) = self.path.clone() {
                let _ = self.load(&p);
            }
            self.ended = false;
        }
        if let Some(s) = &self.sink {
            s.play();
            self.playing = true;
        }
    }

    pub fn pause(&mut self) {
        if let Some(s) = &self.sink {
            s.pause();
        }
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn stop(&mut self) {
        self.stop_internal();
        self.position = 0.0;
        self.pending_reload = None;
        self.ended = false;
    }

    pub fn seek(&mut self, pos: f64) {
        let pos = pos.clamp(0.0, self.duration.max(0.0));
        let backward = pos < self.position - 0.01;
        self.position = pos;
        self.ended = false;
        if backward {
            // Geri seek rodio/symphonia'da sessizce başarısız olabiliyor:
            // doğrudan yeniden yükle-ileri-sar yolunu kullan (tick/play telafi eder)
            self.pending_reload = Some(pos);
            return;
        }
        let ok = match &self.sink {
            Some(s) => s.try_seek(Duration::from_secs_f64(pos)).is_ok() && !s.empty(),
            None => false,
        };
        if ok {
            self.pending_reload = None;
            self.pos_offset = 0.0;
        } else {
            self.pending_reload = Some(pos);
        }
    }

    fn seek_ok(&mut self, pos: f64) -> bool {
        let pos = pos.clamp(0.0, self.duration.max(0.0));
        match &self.sink {
            Some(s) => {
                if s.try_seek(Duration::from_secs_f64(pos)).is_ok() {
                    self.position = pos;
                    self.pos_offset = 0.0;
                    true
                } else {
                    false
                }
            }
            None => false,
        }
    }

    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 16.0);
        if let Some(s) = &self.sink {
            s.set_volume(self.volume as f32);
        }
    }

    pub fn tick(&mut self, range: Option<(f64, f64)>, loop_whole: bool, locked: bool) {
        if locked {
            return;
        }
        // Başarısız seek telafisi (sürükleme bitince tek seferlik)
        if let Some(t) = self.pending_reload.take() {
            self.reload_from(t);
            return;
        }
        if !self.playing {
            return;
        }
        let (pos, empty) = match &self.sink {
            Some(s) => (self.pos_offset + s.get_pos().as_secs_f64(), s.empty()),
            None => return,
        };
        self.position = pos.min(self.duration.max(0.0));
        // Seçili aralık döngüsü (HTML: Loop düğmesinden bağımsız)
        if let Some((a, b)) = range {
            if b > a && pos >= b {
                self.seek(a);
                return;
            }
        }
        // Bitiş: get_pos() tam süreye ulaşmayabilir; empty() ile de yakala
        let at_end = empty || (self.duration > 0.0 && pos >= self.duration - 0.2);
        if at_end {
            if loop_whole {
                self.reload_from(0.0);
            } else {
                self.ended = true;
                self.playing = false;
                self.position = self.duration;
                if let Some(s) = &self.sink {
                    s.pause();
                }
            }
        }
    }

    fn reload_from(&mut self, target: f64) {
        let was_playing = self.playing;
        if let Some(bytes) = self.data.clone() {
            if self.load_bytes_at(bytes, target).is_ok() && was_playing {
                self.play();
            }
            return;
        }
        let Some(p) = self.path.clone() else { return };
        if self.load(&p).is_ok() {
            if !self.seek_ok(target) {
                // Taze decoder'da ileri seek de tutmazsa atlayarak yükle
                let _ = self.load_at(&p, target);
            }
            self.position = target.clamp(0.0, self.duration.max(0.0));
            if was_playing {
                self.play();
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }
}

pub fn decode_waveform(path: &Path) -> Result<(Vec<f32>, f64, u32), String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let decoder = Decoder::new(reader).map_err(|e| e.to_string())?;
    let sample_rate = decoder.sample_rate().get() as f64;
    let channels = decoder.channels().get().max(1) as usize;
    let mut mono = Vec::new();
    let mut sum = 0.0f32;
    let mut count = 0usize;
    for sample in decoder {
        sum += sample;
        count += 1;
        if count == channels {
            mono.push(sum / channels as f32);
            sum = 0.0;
            count = 0;
        }
    }
    let dur = if sample_rate > 0.0 {
        mono.len() as f64 / sample_rate
    } else {
        0.0
    };
    Ok((mono, dur, sample_rate as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eq_peaking_boosts_its_band() {
        fn rms_after(gains: [f64; 5]) -> f64 {
            let src = rodio::source::SineWave::new(1000.0);
            let mut eq = EqSource::new(src, &gains, true);
            let samples: Vec<f32> = eq.by_ref().take(44100).collect();
            let tail = &samples[20000..];
            (tail.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt()
        }
        let plain = rms_after([0.0; 5]);
        let boosted = rms_after([0.0, 0.0, 12.0, 0.0, 0.0]);
        let cut = rms_after([0.0, 0.0, -12.0, 0.0, 0.0]);
        assert!(boosted > plain * 2.0, "boosted {boosted} plain {plain}");
        assert!(cut < plain * 0.6, "cut {cut} plain {plain}");
    }
}

pub fn compute_peaks(samples: &[f32], bars: usize) -> Vec<f32> {
    if samples.is_empty() || bars == 0 {
        return Vec::new();
    }
    let mut peaks = vec![0.0f32; bars];
    let block = (samples.len() / bars).max(1);
    for i in 0..bars {
        let start = i * block;
        if start >= samples.len() {
            break;
        }
        let end = ((i + 1) * block).min(samples.len());
        let mut peak = 0.0f32;
        let step = ((end - start) / 200).max(1);
        let mut j = start;
        while j < end {
            peak = peak.max(samples[j].abs());
            j += step;
        }
        peaks[i] = peak;
    }
    peaks
}
