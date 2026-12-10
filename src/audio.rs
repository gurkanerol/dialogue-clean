use rodio::{Decoder, MixerDeviceSink, Player as RodioPlayer, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Player {
    handle: Option<MixerDeviceSink>,
    sink: Option<RodioPlayer>,
    path: Option<PathBuf>,
    pending_reload: Option<f64>,
    ended: bool,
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
            pending_reload: None,
            ended: false,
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
            sink.append(decoder.skip_duration(Duration::from_secs_f64(pos)));
        } else {
            sink.append(decoder);
        }
        sink.pause();
        self.sink = Some(sink);
        self.path = Some(path.to_path_buf());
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
            return;
        }
        let at_end = self.ended
            || (self.duration > 0.0 && self.position >= self.duration - 0.2)
            || self.sink.as_ref().map_or(false, |s| s.empty());
        if at_end {
            // Web <audio>: bitişte play() başa döner. Decoder tükenmiştir; baştan yükle.
            if let Some(p) = self.path.clone() {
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
                    true
                } else {
                    false
                }
            }
            None => false,
        }
    }

    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 1.0);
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
            Some(s) => (s.get_pos().as_secs_f64(), s.empty()),
            None => return,
        };
        self.position = pos;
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

pub fn decode_waveform(path: &Path) -> Result<(Vec<f32>, f64), String> {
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
    Ok((mono, dur))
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
