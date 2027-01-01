//! Воспроизведение: два ffmpeg (кадры и звук), часы идут по звуку, опоздавшие кадры пропускаются.
use crate::term::{Codec, Pic, Raw};
use crate::yt::Streams;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Sound { buf: Mutex<VecDeque<f32>>, played: AtomicU64, hold: AtomicBool, done: AtomicBool, quit: AtomicBool, volume: AtomicU32 }

/// Звуковая карта, одна на всю программу. Новое видео подставляет сюда свой поток.
pub struct Speaker { _stream: cpal::Stream, now: Arc<Mutex<Option<Arc<Sound>>>>, rate: u32, channels: u16 }
impl Speaker {
    pub fn open() -> Option<Speaker> {
        let dev = cpal::default_host().default_output_device()?;
        let cfg = dev.default_output_config().ok()?;
        if cfg.sample_format() != cpal::SampleFormat::F32 { return None; }
        let cfg: cpal::StreamConfig = cfg.into();
        let now: Arc<Mutex<Option<Arc<Sound>>>> = Default::default();
        let (src, ch) = (now.clone(), cfg.channels as usize);
        let stream = dev.build_output_stream(&cfg, move |out: &mut [f32], _: &_| {
            out.fill(0.0);
            let Some(s) = src.lock().unwrap().clone() else { return };
            if s.hold.load(Relaxed) { return; }
            let vol = f32::from_bits(s.volume.load(Relaxed));
            let mut b = s.buf.lock().unwrap();
            let n = b.len().min(out.len());
            for (o, v) in out.iter_mut().zip(b.drain(..n)) { *o = v * vol; }
            // Звук кончился раньше видео: часы идут дальше по тишине. Просто не успел скачаться: стоят.
            let n = if s.done.load(Relaxed) { out.len() } else { n };
            s.played.fetch_add((n / ch) as u64, Relaxed);
        }, |_| {}, None).ok()?;
        stream.play().ok()?;
        Some(Speaker { _stream: stream, now, rate: cfg.sample_rate.0, channels: cfg.channels })
    }
}

pub struct Frame { pub pts: f64, pub pic: Pic }
struct Kill(Child);
impl Drop for Kill { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

pub struct Player {
    pub s: Streams,
    pub size: (usize, usize),
    speed: f64,
    audio: bool,
    frames: Receiver<Frame>,
    next: Option<Frame>,
    ended: bool,
    sound: Option<Arc<Sound>>,
    rate: u32,
    from: f64,
    wall: (f64, Instant),
    _procs: Vec<Kill>,
    error: Arc<Mutex<String>>,
    pub paused: bool,
    pub waiting: bool,
    dry: Option<Instant>,
    pub shown: u64,
    pub dropped: u64,
    pub worst: f64,
}

fn ffmpeg(url: &str, from: f64) -> Command {
    let mut c = Command::new("ffmpeg");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c.args(["-v", "error", "-nostdin"]);
    if url.contains("/videoplayback") {
        c.args(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"]);
        // Запрос «с середины и до конца» YouTube почти не отдаёт, и перемотка виснет. Кусками летит.
        if chunks() { c.args(["-multiple_requests", "1", "-request_size", "2000000"]); }
    }
    if from > 0.0 { c.args(["-ss", &format!("{from:.3}")]); }
    c.args(["-i", url]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}
/// -request_size появился в ffmpeg 8.1, старый с ним не запустится.
fn chunks() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| Command::new("ffmpeg").args(["-hide_banner", "-h", "protocol=http"]).stdin(Stdio::null()).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("-request_size")))
}
/// Последняя жалоба ffmpeg. Читать надо всегда, иначе он встанет на полной трубе.
fn complaints(c: &mut Child, to: &Arc<Mutex<String>>) {
    let (e, to) = (c.stderr.take().unwrap(), to.clone());
    std::thread::spawn(move || for l in std::io::BufRead::lines(BufReader::new(e)).map_while(Result::ok) { if !l.trim().is_empty() { *to.lock().unwrap() = l.split("] ").last().unwrap_or("").chars().take(200).collect(); } });
}
fn even(x: f64) -> usize { ((x / 2.0).round() as usize * 2).max(2) }

/// Как играть.
#[derive(Clone, Copy)]
pub struct Set { pub height: u32, pub fps: f64, pub codec: Codec, pub speed: f64, pub audio: bool }

impl Player {
    pub fn start(s: Streams, from: f64, set: Set, volume: f32, spk: Option<&Speaker>) -> Result<Player, String> {
        let Set { height, fps: max_fps, codec, speed, audio } = set;
        let height = if codec == Codec::Raw { 180 } else { height };
        let fps = s.fps.clamp(1.0, max_fps);
        let k = (height as f64 / s.h.min(s.w)).min(1.0);
        let (w, h) = (even(s.w * k), even(s.h * k));
        let mut c = ffmpeg(&s.video, from);
        c.args(["-map", "0:v:0", "-an", "-vf", &format!("setpts=PTS/{speed},fps={fps},scale={w}:{h}")]);
        match codec {
            Codec::Jpeg => c.args(["-c:v", "mjpeg", "-q:v", "4", "-pix_fmt", "yuvj420p", "-f", "mjpeg", "-"]),
            Codec::Rgb | Codec::Raw => c.args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]),
        };
        let error: Arc<Mutex<String>> = Default::default();
        let (tx, frames) = sync_channel(40);
        let mut procs = vec![];
        // Только звук: картинку не качаем вовсе
        if !audio {
        let mut v = Kill(c.spawn().map_err(|e| format!("не запускается ffmpeg: {e}"))?);
        complaints(&mut v.0, &error);
        let pipe = v.0.stdout.take().unwrap();
        procs.push(v);
        std::thread::spawn(move || {
            let mut r = BufReader::with_capacity(1 << 20, pipe);
            let mut n = 0u64;
            let mut raw = vec![0u8; if codec == Codec::Jpeg { 0 } else { w * h * 3 }];
            loop {
                let pic = match codec {
                    Codec::Jpeg => match jpeg(&mut r) { Some(d) => Pic::Jpeg(d), None => break },
                    Codec::Rgb => { if r.read_exact(&mut raw).is_err() { break; } Pic::rgb(w, h, &raw) }
                    Codec::Raw => { if r.read_exact(&mut raw).is_err() { break; } Pic::Raw(Arc::new(Raw { w, h, d: raw.clone() })) }
                };
                if tx.send(Frame { pts: from + n as f64 / fps * speed, pic }).is_err() { break; }
                n += 1;
            }
        });
        } else { drop(tx); }
        let mut sound = None;
        if let Some(sp) = spk {
            let src = s.audio.as_deref().unwrap_or(&s.video);
            let mut c = ffmpeg(src, from);
            if speed != 1.0 { c.args(["-af", &format!("atempo={speed}")]); }
            c.args(["-map", "0:a:0", "-vn", "-f", "f32le", "-ar", &sp.rate.to_string(), "-ac", &sp.channels.to_string(), "-"]);
            let mut a = Kill(c.spawn().map_err(|e| format!("не запускается ffmpeg: {e}"))?);
            complaints(&mut a.0, &if audio { error.clone() } else { Default::default() });
            let snd = Arc::new(Sound::default());
            snd.hold.store(true, Relaxed);
            let mut pipe = a.0.stdout.take().unwrap();
            let (out, max) = (snd.clone(), (sp.rate * sp.channels as u32 * 2) as usize);
            std::thread::spawn(move || {
                let (mut b, mut have) = (vec![0u8; 32768], 0);
                while !out.quit.load(Relaxed) {
                    if out.buf.lock().unwrap().len() > max { std::thread::sleep(Duration::from_millis(20)); continue; }
                    let Ok(n) = pipe.read(&mut b[have..]) else { break };
                    if n == 0 { break; }
                    have += n;
                    let full = have / 4 * 4;
                    out.buf.lock().unwrap().extend(b[..full].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
                    b.copy_within(full..have, 0);
                    have -= full;
                }
                out.done.store(true, Relaxed);
            });
            *sp.now.lock().unwrap() = Some(snd.clone());
            sound = Some(snd);
            procs.push(a);
        }
        let p = Player { s, size: (w, h), speed, audio, frames, next: None, ended: false, sound, rate: spk.map_or(1, |s| s.rate), from, wall: (from, Instant::now()), _procs: procs, error,
            paused: false, waiting: true, dry: None, shown: 0, dropped: 0, worst: 0.0 };
        p.volume(volume);
        Ok(p)
    }
    pub fn volume(&self, v: f32) { if let Some(s) = &self.sound { s.volume.store((v * v).to_bits(), Relaxed); } }
    pub fn time(&self) -> f64 {
        match &self.sound {
            Some(s) => self.from + s.played.load(Relaxed) as f64 / self.rate as f64 * self.speed,
            None if self.paused || self.waiting => self.wall.0,
            None => self.wall.0 + self.wall.1.elapsed().as_secs_f64() * self.speed,
        }
    }
    fn hold(&mut self, f: impl FnOnce(&mut Self)) {
        let t = self.time();
        f(self);
        self.wall = (t, Instant::now());
        if let Some(s) = &self.sound { s.hold.store(self.paused || self.waiting, Relaxed); }
    }
    pub fn pause(&mut self) { self.hold(|p| p.paused = !p.paused); }
    fn pull(&mut self) {
        if self.next.is_none() && !self.ended {
            match self.frames.try_recv() { Ok(f) => self.next = Some(f), Err(TryRecvError::Disconnected) => self.ended = true, Err(TryRecvError::Empty) => {} }
        }
    }
    /// Кадр, который пора показать, если он есть.
    pub fn tick(&mut self) -> Option<Frame> {
        self.pull();
        if self.waiting {
            let sound = self.sound.as_ref().is_none_or(|s| s.done.load(Relaxed) || s.buf.lock().unwrap().len() > self.rate as usize / 4);
            // Первый кадр показываем сразу, даже если звук ещё качается
            if self.shown == 0 && self.next.is_some() { self.shown = 1; return self.next.take(); }
            if (self.next.is_some() || self.ended) && sound { self.hold(|p| p.waiting = false); }
            return None;
        }
        if self.paused { return None; }
        let t = self.time();
        let mut due = None;
        loop {
            self.pull();
            if self.next.as_ref().is_none_or(|f| f.pts > t) { break; }
            if due.is_some() { self.dropped += 1; }
            due = self.next.take();
        }
        if let Some(f) = &due { self.shown += 1; self.worst = self.worst.max(t - f.pts); }
        let silent = self.sound.as_ref().is_some_and(|s| !s.done.load(Relaxed) && s.buf.lock().unwrap().is_empty());
        if !silent && (self.ended || self.next.is_some()) { self.dry = None; return due; }
        // Миг пустоты ничего не значит, а вот дольше 150 мс это уже сеть: встаём и копим
        if self.dry.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(150) { self.dry = None; self.hold(|p| p.waiting = true); }
        due
    }
    /// Играет уже достаточно долго, чтобы забыть прошлые обрывы.
    pub fn healthy(&self) -> bool { self.shown > 150 || (self.audio && self.time() > self.from + 8.0) }
    pub fn error(&self) -> String { self.error.lock().unwrap().clone() }
    /// Поток кончился раньше самого видео: сеть или протухший адрес.
    pub fn cut(&self) -> bool { self.over() && ((self.shown == 0 && !self.audio) || self.s.secs.is_some_and(|d| self.time() < d - 3.0)) }
    fn over(&self) -> bool {
        if !self.audio { return self.ended && self.next.is_none(); }
        match &self.sound { Some(s) => s.done.load(Relaxed) && s.buf.lock().unwrap().is_empty(), None => self.s.secs.is_some_and(|d| self.time() >= d) }
    }
    pub fn finished(&self) -> bool { self.over() && !self.waiting }
}
impl Drop for Player {
    fn drop(&mut self) { if let Some(s) = &self.sound { s.hold.store(true, Relaxed); s.quit.store(true, Relaxed); } }
}

/// Один JPEG из потока. Внутри сжатых данных байт FF всегда экранирован, поэтому FFD9 это конец кадра.
fn jpeg(r: &mut impl std::io::BufRead) -> Option<Vec<u8>> {
    let mut out = vec![];
    loop {
        if r.read_until(0xd9, &mut out).ok()? == 0 { return None; }
        if out.len() > 3 && out.ends_with(&[0xff, 0xd9]) { return out.starts_with(&[0xff, 0xd8]).then_some(out); }
    }
}

#[cfg(test)]
mod tests {
    #[test] fn splits_jpeg() {
        let mut d = &b"\xff\xd8ab\xd9c\xff\xd9\xff\xd8z\xff\xd9\xff\xd8cut"[..];
        assert_eq!(super::jpeg(&mut d).unwrap(), b"\xff\xd8ab\xd9c\xff\xd9");
        assert_eq!(super::jpeg(&mut d).unwrap(), b"\xff\xd8z\xff\xd9");
        assert!(super::jpeg(&mut d).is_none());
    }
}
