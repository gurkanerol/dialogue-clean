use rodio::{Decoder, MixerDeviceSink, Player as RodioPlayer, Source};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

pub struct Player {
    handle: Option<MixerDeviceSink>,
    sink: Option<RodioPlayer>,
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
        sink.append(decoder);
        sink.pause();
        self.sink = Some(sink);
        self.position = 0.0;
        self.playing = false;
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
    }

    pub fn seek(&mut self, pos: f64) {
        let pos = pos.clamp(0.0, self.duration.max(0.0));
        if let Some(s) = &self.sink {
            let _ = s.try_seek(Duration::from_secs_f64(pos));
        }
        self.position = pos;
    }

    pub fn set_volume(&mut self, v: f64) {
        self.volume = v.clamp(0.0, 1.0);
        if let Some(s) = &self.sink {
            s.set_volume(self.volume as f32);
        }
    }

    pub fn tick(&mut self, range: Option<(f64, f64)>) {
        if let Some(s) = &self.sink {
            if self.playing {
                let pos = s.get_pos().as_secs_f64();
                self.position = pos;
                if let Some((a, b)) = range {
                    if b > a && pos >= b {
                        self.seek(a);
                    }
                }
                if pos >= self.duration && self.duration > 0.0 {
                    self.playing = false;
                    self.position = self.duration;
                }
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
