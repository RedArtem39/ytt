//! ytt: YouTube в терминале.
mod canvas;
mod player;
mod store;
mod term;
mod ui;
mod yt;
use canvas::{Canvas, Rect};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use player::{Player, Set, Speaker};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use store::{Chan, LATER, Mode, Store};
use term::{Codec, Out, Pic, Raw};
use yt::{Source, Streams, Video};

const HELP: &str = "ytt [запрос или ссылка]

  -q, --quality 480   качество: 240, 360, 480, 720, 1080
  --fps 30            предел кадров в секунду
  --mute              начать без звука
  --codec jpeg|rgb    чем слать картинки (jpeg только для Iskra, rgb для любого терминала с Kitty graphics)
  --cell 0.5          ширина клетки к высоте, если картинка сплющена";
pub const QUALITY: [u32; 5] = [240, 360, 480, 720, 1080];
/// Темы для вкладок вверху, включаются в настройках.
pub const TOPICS: [(&str, &str); 7] = [("Музыка", "музыка новинки"), ("Игры", "игры прохождение"), ("Юмор", "юмор приколы"), ("Кино", "трейлеры фильмов"), ("Новости", "новости сегодня"), ("Техника", "обзор техники"), ("Эфиры", "прямой эфир сейчас")];
pub const SPEEDS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
pub const RECOMMENDED: &str = ":ytrec";
pub const VIDEO: u32 = 1;
pub const THUMB: (u32, u32) = (320, 180);
const KEEP: usize = 250; // превью в памяти терминала

#[derive(Clone, PartialEq, Debug)]
pub enum Act { None, Focus, Clear, Search, Hint(usize), Home, Go(Source), Back, Play(usize), PlayNext(usize), Scroll(i32, i32), Pause, Prev, Next, Mute, Volume(i32, i32), Seek(i32, i32), Quality(u32), Full, Dock, Undock, Close, Channel, Auto, Settings, Set(Opt), Pick(Opt, usize), Unskip,
    Side, Audio, Open(Menu), Shut, Keep(String), NewList, Follow(Chan), Caption(Option<usize>), Speed(f64), DropList(String), Import }
/// Всплывающее меню.
#[derive(Clone, PartialEq, Debug)]
pub enum Menu { Save(Video), Captions, Speed, Name(Option<Video>) }
pub struct Popup { pub kind: Menu, pub at: (i32, i32), pub sel: usize }
/// Строка в настройках.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Opt { Skip(usize), Auto, Resume, Fps60, Record, Hints, Forget, Unfollow, Topic(usize), Mode, Account, Note }
/// Картинка превью: либо уже лежит в терминале, либо пиксели для рисования символами.
#[derive(Clone)]
pub enum Shot { Id(u32), Raw(Arc<Raw>) }
enum Msg { List(u64, Result<Vec<Video>, String>), Part(u64, Vec<Video>), Next(String, Vec<Video>), Thumb(String, Option<Pic>), Streams(u64, Result<Streams, String>), Hints(String, Vec<String>), Skips(String, Vec<yt::Skip>),
    Cues(String, Result<Vec<yt::Cue>, String>), Lists(String, Result<Vec<(String, String)>, String>), Import(String, Result<Vec<(String, String)>, String>), Note(String) }

pub struct Page { id: u64, pub src: Source, pub list: Vec<Video>, pub sel: usize, pub scroll: f64, to: f64, pub loading: bool, end: bool, pub err: String }

pub struct App {
    out: Out,
    cv: Canvas,
    hots: Vec<(Rect, Act)>,
    hover: Option<Act>,
    mouse: (i32, i32),
    drag: Option<Act>,
    keys: bool, // ходим клавишами: подсвечиваем выбранную карточку
    tick: u64,
    cell: f64,
    view_h: i32,

    query: Vec<char>,
    cursor: usize,
    typing: bool,
    hints: Vec<String>,
    hint: Option<usize>,
    ask: Option<Instant>,

    pages: Vec<Page>,
    thumbs: HashMap<String, (Option<Shot>, u64)>,
    last_id: u32,

    popup: Option<Popup>,
    name: String, // название нового плейлиста
    side_scroll: i32,
    acc_lists: Vec<(String, String)>, // плейлисты аккаунта
    acc_for: String,
    browsers: Vec<(String, String)>,

    settings: bool,
    set_sel: usize,
    set_scroll: i32,
    sure_all: bool, // то же про отписку от всех
    sure: bool, // спросили, точно ли стереть историю
    skips: Vec<yt::Skip>,
    skips_for: String,
    kept: Vec<f64>, // куски, которые попросили вернуть
    note: Option<(String, Option<f64>, Instant)>, // с временем, если можно вернуться
    trail: Vec<Video>,

    watching: bool,
    full: bool,
    player: Option<Player>,
    frame: Option<Arc<Raw>>, // кадр для вывода символами
    audio: bool,
    speed: f64,
    cap: Option<usize>,
    cues: Vec<yt::Cue>,
    cues_for: String,
    say: Vec<String>,
    playing: Video,
    date: String,
    ended: bool,
    error: String,
    next: Vec<Video>,
    next_for: String,
    next_ready: bool,
    next_scroll: i32,
    next_area: Rect,
    from: f64,
    tries: u32,
    run: u64,
    seek_to: Option<(f64, Instant)>,
    saved: Instant,
    muted: bool,
    store: Store,
    speaker: Option<Speaker>,
    fps: f64,
    codec: Codec,

    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    jobs: Sender<(String, Codec)>,
    dirty: bool,
    drawn: Instant,
    quit: bool,
}

fn main() {
    let (mut words, mut fps, mut cell, mut muted, mut store) = (vec![], 0.0, 0.5, false, Store::load());
    let mut codec = if std::env::var("TERM_PROGRAM").is_ok_and(|t| t == "iskra") { Codec::Jpeg } else { Codec::Rgb };
    let mut args = std::env::args().skip(1);
    let die = |s: &str| -> ! { eprintln!("{s}"); std::process::exit(2) };
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| die(&format!("после {a} нужно значение")));
        match a.as_str() {
            "-h" | "--help" => { println!("{HELP}"); return; }
            "-q" | "--quality" => store.quality = val().trim_end_matches('p').parse().ok().filter(|q| QUALITY.contains(q)).unwrap_or_else(|| die("качество: 240, 360, 480, 720 или 1080")),
            "--fps" => fps = val().parse().ok().filter(|f| (1.0..=60.0).contains(f)).unwrap_or_else(|| die("fps: от 1 до 60")),
            "--cell" => cell = val().parse().ok().filter(|c| (0.2..=2.0).contains(c)).unwrap_or_else(|| die("cell: от 0.2 до 2")),
            "--mute" => muted = true,
            "--codec" => codec = match val().as_str() { "jpeg" => Codec::Jpeg, "rgb" => Codec::Rgb, _ => die("codec: jpeg или rgb") },
            s if s.starts_with('-') => die(&format!("не знаю {s}\n\n{HELP}")),
            _ => words.push(a),
        }
    }
    if crossterm::terminal::enable_raw_mode().is_err() { die("ytt работает только в терминале"); }
    let (tx, rx) = channel();
    // Превью качают четыре потока
    let (jobs, queue) = channel::<(String, Codec)>();
    let queue = Arc::new(std::sync::Mutex::new(queue));
    for _ in 0..4 {
        let (q, tx) = (queue.clone(), tx.clone());
        std::thread::spawn(move || loop {
            let Ok((id, codec)) = q.lock().unwrap().recv() else { return };
            let p = yt::thumb(id.trim_start_matches('♪')).and_then(|d| Pic::from_jpeg(d, codec));
            let _ = tx.send(Msg::Thumb(id, p));
        });
    }
    if fps == 0.0 { fps = if store.fps60 { 60.0 } else { 30.0 }; }
    let now = Instant::now();
    let mut a = App {
        out: Out::new(), cv: Canvas::new(), hots: vec![], hover: None, mouse: (-1, -1), drag: None, keys: false, tick: 0, cell, view_h: 20,
        query: vec![], cursor: 0, typing: false, hints: vec![], hint: None, ask: None, pages: vec![], thumbs: HashMap::new(), last_id: 100,
        popup: None, name: String::new(), side_scroll: 0, acc_lists: vec![], acc_for: String::new(), browsers: vec![],
        settings: false, set_sel: 0, set_scroll: 0, sure: false, sure_all: false, skips: vec![], skips_for: String::new(), kept: vec![], note: None, trail: vec![],
        watching: false, full: false, player: None, frame: None, audio: false, speed: 1.0, cap: None, cues: vec![], cues_for: String::new(), say: vec![], playing: Video::default(), date: String::new(), ended: false, error: String::new(), next: vec![], next_for: String::new(), next_ready: false, next_scroll: 0,
        next_area: Rect::new(0, 0, 0, 0), from: 0.0, tries: 0, run: 0, seek_to: None, saved: now, muted, store, speaker: Speaker::open(), fps, codec, tx, rx, jobs, dirty: true, drawn: now, quit: false,
    };
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::EnterAlternateScreen, event::EnableMouseCapture);
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| { leave(); hook(i); }));
    a.out.put("\x1b]2;ytt\x07");
    let q = words.join(" ");
    if yt::is_url(&q) {
        // Главная загрузится, когда на неё перейдут: сначала видео
        let h = a.home();
        a.push(h);
        a.open(yt::by_url(&q), None);
    } else {
        a.go(if q.is_empty() { a.home() } else { Source::Search(q.clone()) });
        a.set_query(&q);
    }
    while !a.quit { a.step(); }
    a.stats();
    a.remember();
    a.player = None;
    a.out.put("\x1b_Ga=d,d=A,q=2\x1b\\");
    a.out.flush();
    leave();
    a.out.restore();
    std::process::exit(0); // не ждём yt-dlp, который ещё что-то ищет
}
fn leave() {
    let _ = crossterm::execute!(std::io::stdout(), event::DisableMouseCapture, crossterm::terminal::LeaveAlternateScreen, crossterm::cursor::Show);
    let _ = crossterm::terminal::disable_raw_mode();
}
/// Буква на той же клавише в латинской раскладке.
fn latin(c: char) -> char {
    let (ru, en) = ("йцукенгшщзфывапролдячсмить", "qwertyuiopasdfghjklzxcvbnm");
    let c = c.to_lowercase().next().unwrap_or(c);
    ru.chars().position(|r| r == c).and_then(|i| en.chars().nth(i)).unwrap_or(c)
}

impl App {
    fn step(&mut self) {
        let moving = (self.page().to - self.page().scroll).abs() > 0.01;
        let busy = self.page().loading || (self.active() && self.player.as_ref().is_none_or(|p| p.waiting) && !self.ended);
        let wait = if self.player.as_ref().is_some_and(|p| !p.paused || p.waiting) { 2 } else if moving { 12 } else if busy || self.ask.is_some() { 60 } else { 150 };
        if event::poll(Duration::from_millis(wait)).unwrap_or(false) {
            // Всё, что накопилось, разом: мышь присылает события пачками
            loop {
                match event::read() {
                    Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => { self.key(k.code, k.modifiers); self.dirty = true; }
                    Ok(Event::Mouse(m)) => self.on_mouse(m.kind, m.column as i32, m.row as i32),
                    Ok(Event::Resize(..)) => self.dirty = true,
                    Ok(_) => {}
                    Err(_) => { self.quit = true; break; }
                }
                if self.quit || !event::poll(Duration::ZERO).unwrap_or(false) { break; }
            }
        }
        while let Ok(m) = self.rx.try_recv() { self.message(m); self.dirty = true; }
        if self.ask.is_some_and(|t| t.elapsed() > Duration::from_millis(180)) {
            self.ask = None;
            let (q, tx) = (self.query.iter().collect::<String>(), self.tx.clone());
            if q.trim().is_empty() || yt::is_url(&q) || !self.store.hints { self.hints.clear(); self.dirty = true; } else { std::thread::spawn(move || { let h = yt::suggest(&q); let _ = tx.send(Msg::Hints(q, h)); }); }
        }
        if self.seek_to.is_some_and(|s| s.1.elapsed() > Duration::from_millis(220)) && self.drag.is_none() { let t = self.seek_to.take().unwrap().0; self.seek(t); }
        self.play();
        self.skip();
        if self.note.as_ref().is_some_and(|n| n.2.elapsed() > Duration::from_secs(7)) { self.note = None; self.dirty = true; }
        let say = self.player.as_ref().filter(|_| self.cap.is_some()).map_or(vec![], |p| yt::say(&self.cues, p.time()));
        if say != self.say { self.say = say; self.dirty = true; }
        if self.saved.elapsed() > Duration::from_secs(10) { self.remember(); }
        let since = self.drawn.elapsed().as_millis();
        if moving && since >= 12 {
            let p = self.page_mut();
            p.scroll += (p.to - p.scroll) * (since as f64 / 60.0).min(1.0);
            if (p.to - p.scroll).abs() < 0.3 { p.scroll = p.to; }
            self.dirty = true;
        }
        if since >= 250 && self.player.is_some() || since >= 80 && busy { self.dirty = true; }
        if self.dirty && since >= 8 { self.dirty = false; self.drawn = Instant::now(); self.draw(); self.more(); }
        if !self.out.buf.is_empty() { self.out.flush(); }
    }

    // ---- страницы

    pub fn page(&self) -> &Page { self.pages.last().unwrap() }
    fn page_mut(&mut self) -> &mut Page { self.pages.last_mut().unwrap() }
    fn home(&self) -> Source {
        if !self.store.account.is_empty() { return Source::Feed { name: "Главная".into(), url: RECOMMENDED.into() }; }
        self.by_history()
    }
    fn by_history(&self) -> Source { Source::Home(self.store.history.first().map(|v| (v.id.clone(), v.title.clone()))) }
    fn go(&mut self, src: Source) { self.push(src); if !self.page().end { self.fetch(); } }
    fn push(&mut self, src: Source) {
        self.tick += 1;
        let own = match &src { Source::History | Source::List(_) => true, Source::Subs => self.store.lib.chans.is_empty(), _ => false };
        let list = self.own(&src);
        self.pages.push(Page { id: self.run * 1_000_000 + self.tick, src, list, sel: 0, scroll: 0.0, to: 0.0, loading: false, end: own, err: String::new() });
        if self.pages.len() > 20 { self.pages.remove(0); }
        (self.watching, self.full, self.typing, self.settings, self.sure, self.dirty) = (false, false, false, false, false, true);
        self.hints.clear();
        self.popup = None;
    }
    /// Списки, которые лежат у нас и качать их не надо.
    fn own(&self, src: &Source) -> Vec<Video> {
        match src { Source::History => self.store.history.clone(), Source::List(n) => self.store.list(n).map_or(vec![], |l| l.items.clone()), _ => vec![] }
    }
    /// Библиотека поменялась: обновляем открытые списки.
    fn refresh(&mut self) {
        for i in 0..self.pages.len() {
            if let Source::List(_) = &self.pages[i].src { let l = self.own(&self.pages[i].src.clone()); let p = &mut self.pages[i]; p.sel = p.sel.min(l.len().saturating_sub(1)); p.list = l; }
        }
        let most = self.bottom();
        let p = self.page_mut();
        p.to = p.to.min(most);
    }
    fn tell(&mut self, s: impl Into<String>) { self.note = Some((s.into(), None, Instant::now())); self.dirty = true; }
    fn fetch(&mut self) {
        let tx = self.tx.clone();
        let p = self.page_mut();
        p.loading = true;
        let (id, src, n) = (p.id, p.src.clone(), if p.list.is_empty() { 0 } else { p.list.len().div_ceil(yt::PAGE) * yt::PAGE });
        let (acc, spare) = (self.store.account.clone(), self.by_history());
        if src == Source::Subs { return self.fresh(id); }
        std::thread::spawn(move || {
            let mut r = yt::load(&src, n, &acc);
            // Аккаунт не узнали: главная всё равно должна работать
            if matches!(&src, Source::Feed { url, .. } if url == RECOMMENDED) && let Err(e) = &r {
                if n == 0 { let _ = tx.send(Msg::Note(e.clone())); }
                r = yt::load(&spare, n, "");
            }
            let _ = tx.send(Msg::List(id, r));
        });
    }
    /// Новое у каналов, на которые подписан: по мере ответа, чтобы не ждать самого медленного.
    fn fresh(&mut self, id: u64) {
        let (tx, left) = (self.tx.clone(), Arc::new(std::sync::Mutex::new(self.store.lib.chans.clone())));
        std::thread::spawn(move || {
            let got = std::sync::atomic::AtomicBool::new(false);
            std::thread::scope(|s| for _ in 0..4 {
                s.spawn(|| loop {
                    let Some(c) = left.lock().unwrap().pop() else { return };
                    let v = yt::latest(&c.name, &c.url);
                    if !v.is_empty() { got.store(true, std::sync::atomic::Ordering::Relaxed); let _ = tx.send(Msg::Part(id, v)); }
                });
            });
            let _ = tx.send(Msg::List(id, if got.into_inner() { Ok(vec![]) } else { Err("YouTube не отдал новые видео, попробуй ещё раз".into()) }));
        });
    }
    /// Докрутили почти до низа: просим следующую порцию.
    fn more(&mut self) {
        let most = self.bottom();
        let p = self.page();
        if !self.watching && !self.settings && !p.loading && !p.end && (p.list.is_empty() || p.to > most - 15.0) { self.fetch(); }
    }
    fn bottom(&self) -> f64 {
        let (n, _, _, ch) = self.card();
        (self.page().list.len().div_ceil(n) as i32 * ch - self.view_h).max(0) as f64
    }
    fn scroll(&mut self, d: f64) { let most = self.bottom(); let p = self.page_mut(); p.to = (p.to + d).clamp(0.0, most); self.dirty = true; }
    fn select(&mut self, d: i32) {
        self.keys = true;
        let (_, _, _, ch) = self.card();
        let (cols, h) = (self.card().0, self.view_h);
        let p = self.page_mut();
        if p.list.is_empty() { return; }
        p.sel = (p.sel as i32 + d).clamp(0, p.list.len() as i32 - 1) as usize;
        let y = ((p.sel / cols) as i32 * ch) as f64;
        p.to = p.to.min(y).max(y + ch as f64 - h as f64).max(0.0);
    }
    fn set_query(&mut self, q: &str) { self.query = q.chars().collect(); self.cursor = self.query.len(); }
    fn submit(&mut self) {
        let q = self.query.iter().collect::<String>().trim().to_string();
        (self.typing, self.ask, self.hint) = (false, None, None);
        self.hints.clear();
        if q.is_empty() { return; }
        if yt::is_url(&q) { self.open(yt::by_url(&q), None); } else { self.go(Source::Search(q)); }
    }
    pub fn thumb(&mut self, id: &str) -> Option<Shot> {
        let t = self.tick;
        if let Some(e) = self.thumbs.get_mut(id) { e.1 = t; return e.0.clone(); }
        self.thumbs.insert(id.into(), (None, t));
        let _ = self.jobs.send((id.into(), self.how().codec));
        None
    }

    // ---- ответы

    fn message(&mut self, m: Msg) {
        match m {
            Msg::List(id, r) => if let Some(p) = self.pages.iter_mut().find(|p| p.id == id) {
                p.loading = false;
                if p.src == Source::Subs { p.end = true; if let Err(e) = r { p.err = e; } return; }
                match r {
                    Ok(v) => {
                        let n = p.list.len();
                        for i in v { if !p.list.iter().any(|o| o.id == i.id) { p.list.push(i); } }
                        p.end = p.list.len() == n;
                    }
                    Err(e) => { p.end = true; if p.list.is_empty() { p.err = e; } }
                }
            },
            Msg::Part(id, v) => if let Some(p) = self.pages.iter_mut().find(|p| p.id == id) {
                p.list.extend(v);
                p.list.sort_by(|a, b| b.date.total_cmp(&a.date));
            },
            Msg::Note(s) => self.tell(s),
            Msg::Lists(acc, r) if acc == self.store.account => match r {
                Ok(v) => self.acc_lists = v.into_iter().filter(|l| !l.1.contains("list=WL") && !l.1.contains("list=LL")).collect(),
                Err(e) => self.tell(e),
            },
            Msg::Import(acc, r) if acc == self.store.account => match r {
                Ok(v) => {
                    let n = self.store.lib.chans.len();
                    self.store.follow(v.into_iter().map(|(name, url)| Chan { name, url, acc: true }).collect());
                    let n = self.store.lib.chans.len() - n;
                    self.tell(format!("Добавлено каналов: {n}"));
                }
                Err(e) => self.tell(e),
            },
            Msg::Cues(k, r) if k == self.cues_for => match r { Ok(c) => self.cues = c, Err(e) => { self.cues_for.clear(); self.cap = None; self.tell(format!("Субтитры: {e}")); } },
            Msg::Next(id, v) if id == self.next_for => { self.next_ready = true; if !v.is_empty() { self.next = v; self.next_scroll = 0; } }
            // Пока качалось, вывод переключили: попросим заново
            Msg::Thumb(id, Some(p)) if matches!(p, Pic::Raw(_)) != (self.how().codec == Codec::Raw) => { self.thumbs.remove(&id); }
            Msg::Thumb(id, Some(Pic::Raw(r))) => { let t = self.tick; self.thumbs.insert(id, (Some(Shot::Raw(r)), t)); }
            Msg::Thumb(id, Some(p)) => {
                self.last_id += 1;
                let n = self.last_id;
                self.out.image(n, &p);
                let t = self.tick;
                self.thumbs.insert(id, (Some(Shot::Id(n)), t));
                if self.thumbs.len() > KEEP {
                    // Самое давнее из того, чего сейчас нет на экране
                    if let Some((k, Some(Shot::Id(n)))) = self.thumbs.iter().filter(|e| e.1.0.is_some() && e.1.1 + 2 < t).min_by_key(|e| e.1.1).map(|e| (e.0.clone(), e.1.0.clone())) { self.thumbs.remove(&k); self.out.drop_image(n); }
                }
            }
            Msg::Hints(q, h) => if self.typing && q == self.query.iter().collect::<String>() { self.hints = h; self.hint = None; },
            Msg::Streams(run, r) if run == self.run => {
                let r = r.and_then(|s| {
                    let old = std::mem::replace(&mut self.playing, s.info.clone());
                    if self.playing.title.is_empty() { self.playing.title = old.title; }
                    if self.playing.channel.is_empty() { self.playing.channel = old.channel; }
                    self.date = s.date.clone();
                    self.out.put(&format!("\x1b]2;{}\x07", term::fit(&self.playing.title, 80).trim_end()));
                    self.related();
                    self.similar();
                    self.ask_skips();
                    self.choose_captions(&s.caps);
                    let from = s.secs.map_or(0.0, |d| self.from.min(d - 1.0).max(0.0));
                    Player::start(s, from, self.how(), self.gain(), self.speaker.as_ref())
                });
                match r { Ok(p) => self.player = Some(p), Err(e) => self.fail(e) }
            }
            Msg::Skips(id, v) if id == self.skips_for => self.skips = v,
            _ => {}
        }
    }
    fn how(&self) -> Set {
        Set { height: self.store.quality, fps: self.fps, codec: if self.store.mode == Mode::Kitty { self.codec } else { Codec::Raw }, speed: self.speed, audio: self.audio }
    }
    /// Перезапуск с того же места, когда поменялось «как играть».
    fn restart(&mut self) {
        let Some(p) = &self.player else { return };
        if p.s.secs.is_some() { let t = self.position(); self.seek(t); } else { let v = self.playing.clone(); self.open(v, None); }
    }
    fn captions(&self) -> &[yt::Cap] { self.player.as_ref().map_or(&[], |p| &p.s.caps) }
    /// У нового ролика включаем тот же язык, что выбирали раньше.
    fn choose_captions(&mut self, caps: &[yt::Cap]) {
        let base = |l: &str| l.split('-').next().unwrap_or("").to_string();
        let want = base(&self.store.caps);
        self.cap = if want.is_empty() { None } else { caps.iter().position(|c| c.lang == self.store.caps).or_else(|| caps.iter().position(|c| base(&c.lang) == want)) };
        if let Some(c) = self.cap.map(|i| caps[i].clone()) { self.load_captions(&c); }
    }
    fn load_captions(&mut self, c: &yt::Cap) {
        let key = format!("{} {} {}", self.playing.id, c.lang, c.name);
        if self.cues_for == key { return; }
        self.cues.clear();
        self.cues_for = key.clone();
        let (tx, url) = (self.tx.clone(), c.url.clone());
        std::thread::spawn(move || { let _ = tx.send(Msg::Cues(key, yt::captions(&url))); });
    }
    /// Плейлисты аккаунта для левой панели, один раз.
    fn ask_lists(&mut self) {
        if self.acc_for == self.store.account { return; }
        self.acc_for = self.store.account.clone();
        self.acc_lists.clear();
        let (tx, acc) = (self.tx.clone(), self.acc_for.clone());
        if !acc.is_empty() { std::thread::spawn(move || { let r = yt::account("playlists", &acc); let _ = tx.send(Msg::Lists(acc, r)); }); }
    }
    fn ask_skips(&mut self) {
        let id = self.playing.id.clone();
        if self.store.skip.is_empty() || id.is_empty() || self.skips_for == id { return; }
        let Some(d) = self.playing.secs else { return };
        self.skips.clear();
        self.skips_for = id.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || { let v = yt::skips(&id, d); let _ = tx.send(Msg::Skips(id, v)); });
    }
    /// Дошли до ненужного куска: перепрыгиваем.
    fn skip(&mut self) {
        if self.seek_to.is_some() || self.drag.is_some() || self.skips_for != self.playing.id || self.player.as_ref().is_none_or(|p| p.waiting || p.paused) { return; }
        let t = self.position();
        let Some((s, to)) = yt::skip_at(&self.skips, &self.store.skip, t) else { return };
        if self.kept.iter().any(|&k| k >= s.from && k < to) { return; }
        let what = yt::KINDS.iter().find(|k| k.0 == s.kind).map_or("", |k| k.3);
        self.note = Some((format!("Пропущено: {what}, {}", ui::clock(to - t)), Some(t), Instant::now()));
        self.seek(to);
        self.dirty = true;
    }
    /// Список «Далее»: сначала соседи по выдаче, потом подборка самого YouTube.
    fn related(&mut self) {
        let id = self.playing.id.clone();
        if id.is_empty() || yt::is_url(&self.playing.title) || self.next_for == id { return; }
        self.next_for = id.clone();
        self.next_scroll = 0;
        self.next_ready = false;
        let l = &self.page().list;
        let at = l.iter().position(|v| v.id == id).map_or(0, |i| i + 1);
        self.next = l[at..].iter().filter(|v| v.id != id).cloned().collect();
    }
    /// Запускается, только когда видео уже открылось: вместе они тормозят друг друга.
    fn similar(&mut self) {
        if self.next_ready || self.next_for.is_empty() { return; }
        // Играем плейлист: дальше идёт он, а не подборка
        let p = self.page();
        if !self.next.is_empty() && matches!(&p.src, Source::List(_) | Source::Feed { .. }) && p.list.iter().any(|v| v.id == self.next_for) { self.next_ready = true; return; }
        let (tx, id, title) = (self.tx.clone(), self.next_for.clone(), self.playing.title.clone());
        std::thread::spawn(move || { let v = yt::mix(&id, &title, 0).unwrap_or_default(); let _ = tx.send(Msg::Next(id, v)); });
    }

    // ---- воспроизведение

    fn active(&self) -> bool { !self.playing.url.is_empty() }
    fn gain(&self) -> f32 { if self.muted { 0.0 } else { self.store.volume } }
    fn length(&self) -> Option<f64> { self.player.as_ref().map_or(self.playing.secs, |p| p.s.secs) }
    fn position(&self) -> f64 {
        if let Some(s) = self.seek_to { return s.0; }
        if self.ended { return self.length().unwrap_or(0.0); }
        self.player.as_ref().map_or(self.from, |p| p.time())
    }
    fn remember(&mut self) {
        self.saved = Instant::now();
        if self.player.is_some() || self.ended { let (v, t) = (self.playing.clone(), self.position()); self.store.watched(&v, t); }
        self.store.save();
    }
    /// at: с какого места, None значит «где остановились в прошлый раз».
    fn open(&mut self, v: Video, at: Option<f64>) {
        self.stats();
        self.remember();
        self.run += 1;
        (self.player, self.frame) = (None, None);
        self.out.drop_image(VIDEO);
        self.cv.forget(VIDEO);
        self.from = at.unwrap_or_else(|| self.store.resume_at(&v.id));
        (self.tries, self.ended, self.seek_to, self.dirty) = (0, false, None, true);
        self.error.clear();
        if v.url != self.playing.url {
            self.date.clear();
            (self.watching, self.settings, self.note, self.popup, self.cap) = (true, false, None, None, None);
            self.kept.clear();
            if self.active() { let old = self.playing.clone(); self.trail.push(old); if self.trail.len() > 50 { self.trail.remove(0); } }
        }
        self.playing = v;
        self.related();
        let (tx, run, url, q) = (self.tx.clone(), self.run, self.playing.url.clone(), self.store.quality);
        std::thread::spawn(move || { let _ = tx.send(Msg::Streams(run, yt::streams(&url, q))); });
    }
    fn fail(&mut self, e: String) { self.player = None; self.error = if e.is_empty() { "Не открылось".into() } else { e }; self.ended = true; self.dirty = true; }
    fn close(&mut self) {
        self.stats();
        self.remember();
        self.run += 1;
        (self.player, self.frame) = (None, None);
        self.out.drop_image(VIDEO);
        self.cv.forget(VIDEO);
        self.playing = Video::default();
        (self.watching, self.full, self.ended, self.seek_to) = (false, false, false, None);
        self.out.put("\x1b]2;ytt\x07");
    }
    /// Для проверок: YTT_STATS=файл.
    fn stats(&self) {
        if let (Some(p), Ok(f)) = (&self.player, std::env::var("YTT_STATS")) {
            let _ = std::fs::write(f, format!("показано {} пропущено {} худшее опоздание {:.0} мс, на {:.1} с, отправлено {:.1} МБ\n", p.shown, p.dropped, p.worst * 1e3, p.time(), self.out.sent as f64 / 1e6));
        }
    }
    /// Перезапуск с нужного места. Адреса потоков те же, заново спрашивать YouTube не надо.
    fn seek(&mut self, to: f64) {
        if self.ended && self.error.is_empty() { let v = self.playing.clone(); return self.open(v, Some(to)); }
        let Some(mut p) = self.player.take() else { self.from = to; return };
        let Some(d) = p.s.secs else { self.player = Some(p); return };
        let paused = p.paused;
        let none = Streams { info: Video::default(), date: String::new(), video: String::new(), audio: None, w: 0.0, h: 0.0, fps: 0.0, secs: None, caps: vec![] };
        let s = std::mem::replace(&mut p.s, none);
        drop(p);
        match Player::start(s, to.clamp(0.0, (d - 1.0).max(0.0)), self.how(), self.gain(), self.speaker.as_ref()) {
            Ok(mut n) => { if paused { n.pause(); } self.player = Some(n); }
            Err(e) => self.fail(e),
        }
    }
    fn nudge(&mut self, d: f64) { if let Some(l) = self.length() { self.seek_to = Some(((self.position() + d).clamp(0.0, l), Instant::now())); } }
    fn play(&mut self) {
        let Some(p) = &mut self.player else { return };
        let was = p.waiting;
        let f = p.tick();
        let (cut, finished, t) = (p.cut(), p.finished(), p.time());
        if p.waiting != was { self.dirty = true; }
        if p.healthy() { self.tries = 0; }
        if let Some(f) = f {
            if let Pic::Raw(r) = f.pic { self.frame = Some(r); self.dirty = true; }
            else { match self.cv.placed(VIDEO) {
                Some(i) => { self.out.put("\x1b[?2026h"); self.out.at(i.r.x as u16, i.r.y as u16); self.out.frame(VIDEO, &f.pic, i.r.w, i.r.h, i.src); self.out.put("\x1b[?2026l"); }
                // Первый кадр: места на экране ещё нет, его выделит отрисовка
                None => { self.out.image(VIDEO, &f.pic); self.dirty = true; }
            } }
        }
        if cut {
            let fresh = self.player.as_ref().is_some_and(|p| p.shown == 0);
            if self.tries == 0 && fresh && t > 0.0 {
                // Сразу после перемотки YouTube изредка отвечает мусором, хватает повтора с тем же адресом
                self.tries = 1;
                self.seek(t);
            } else if self.tries < 3 {
                // Берём свежие адреса и продолжаем с того же места
                if let Ok(f) = std::env::var("YTT_STATS") { let p = self.player.as_ref().unwrap(); let _ = std::fs::write(f + ".cut", format!("обрыв на {t:.1}, кадров {}, ffmpeg: {}\n", p.shown, p.error())); }
                let (tries, v) = (self.tries + 1, self.playing.clone());
                self.open(v, Some(t));
                self.tries = tries;
            } else { let e = self.player.as_ref().unwrap().error(); self.fail(format!("Поток оборвался. {e}")); }
        } else if finished {
            self.ended = true;
            self.remember();
            self.player = None;
            self.dirty = true;
            if self.store.auto { self.step_to(1); }
        }
    }
    fn step_to(&mut self, d: i32) {
        let v = if d > 0 { self.next.first().cloned() } else { self.trail.pop() };
        let Some(v) = v else { return };
        let (w, s) = (self.watching, self.settings);
        self.open(v, None);
        if d < 0 { self.trail.pop(); } // иначе «назад» ходило бы по кругу
        (self.watching, self.settings) = (w, s);
    }

    // ---- ввод

    fn act(&mut self, a: Act) {
        self.dirty = true;
        match a {
            Act::None | Act::Scroll(..) | Act::Volume(..) | Act::Seek(..) => {}
            Act::Focus => { self.typing = true; self.ask = Some(Instant::now()); }
            Act::Clear => { self.set_query(""); self.hints.clear(); self.typing = true; }
            Act::Search => self.submit(),
            Act::Hint(i) => if let Some(h) = self.hints.get(i).cloned() { self.set_query(&h); self.submit(); },
            Act::Home => { let h = self.home(); self.pages.clear(); self.go(h); }
            Act::Go(s) => { self.remember(); if self.pages.len() > 1 && self.page().src == s { self.pages.pop(); } self.go(s); }
            Act::Side => { self.store.side = !self.store.side; self.store.save(); }
            Act::Audio => { self.audio = !self.audio; self.frame = None; self.out.drop_image(VIDEO); self.cv.forget(VIDEO); self.restart(); }
            Act::Open(k) => { self.name.clear(); self.sure = false; self.popup = Some(Popup { at: self.mouse, sel: match k { Menu::Speed => SPEEDS.iter().position(|&s| s == self.speed).unwrap_or(2), Menu::Captions => self.cap.map_or(0, |c| c + 1), _ => 0 }, kind: k }); }
            Act::Shut => self.popup = None,
            Act::Keep(l) => if let Some(Popup { kind: Menu::Save(v), .. }) = &self.popup {
                let v = v.clone();
                let on = self.store.toggle(&l, &v);
                self.refresh();
                self.tell(if on { format!("Добавлено: {l}") } else { format!("Убрано: {l}") });
            },
            Act::NewList => { let v = if let Some(Popup { kind: Menu::Save(v), .. }) = &self.popup { Some(v.clone()) } else { None }; self.act(Act::Open(Menu::Name(v))); }
            Act::Follow(c) => {
                self.popup = None;
                if self.store.follows(&c.url) { self.store.edit(|l| l.chans.retain(|o| o.url != c.url)); self.tell(format!("Отписались: {}", c.name)); }
                else { self.tell(format!("Подписались: {}", c.name)); self.store.follow(vec![c]); }
            }
            Act::Caption(i) => {
                self.popup = None;
                self.cap = i;
                let c = i.and_then(|i| self.captions().get(i).cloned());
                self.store.caps = c.as_ref().map_or(String::new(), |c| c.lang.clone());
                if let Some(c) = c { self.load_captions(&c); }
                self.store.save();
            }
            Act::Speed(s) => { self.popup = None; if s != self.speed { self.restart_at(s); } }
            Act::DropList(n) => if std::mem::replace(&mut self.sure, true) {
                self.sure = false;
                self.store.edit(|l| l.lists.retain(|l| l.name != n || n == LATER));
                self.pages.retain(|p| p.src != Source::List(n.clone()));
                if self.pages.is_empty() { self.act(Act::Home); }
            },
            Act::Import => {
                self.tell("Читаю подписки аккаунта");
                let (tx, acc) = (self.tx.clone(), self.store.account.clone());
                std::thread::spawn(move || { let r = yt::account("channels", &acc); let _ = tx.send(Msg::Import(acc, r)); });
            }
            Act::Pick(o, i) => self.pick_option(o, i),
            Act::Settings => { self.settings = !self.settings; (self.typing, self.full, self.sure, self.sure_all, self.set_scroll) = (false, false, false, false, 0); self.hints.clear(); self.popup = None; self.browsers = yt::browsers(); }
            Act::Set(o) => self.set(o),
            Act::Unskip => if let Some((_, Some(t), _)) = self.note.take() { self.kept.push(t); self.seek(t); },
            Act::Back if self.settings => self.settings = false,
            Act::Back => if self.pages.len() > 1 { self.pages.pop(); (self.sure, self.sure_all) = (false, false); },
            Act::Play(i) => if let Some(v) = self.page().list.get(i).cloned() {
                self.page_mut().sel = i;
                if v.id == self.playing.id { self.watching = true; } else { self.open(v, None); }
            },
            Act::PlayNext(i) => if let Some(v) = self.next.get(i).cloned() { self.open(v, None); },
            Act::Pause => if let Some(p) = &mut self.player { p.pause(); } else if self.ended { let v = self.playing.clone(); self.open(v, Some(0.0)); },
            Act::Prev => if self.position() > 5.0 && self.length().is_some() { self.seek_to = Some((0.0, Instant::now())); } else { self.step_to(-1); },
            Act::Next => self.step_to(1),
            Act::Mute => { self.muted = !self.muted; self.loud(0.0); }
            Act::Quality(q) => if q != self.store.quality { self.store.quality = q; let (v, t, w) = (self.playing.clone(), self.position(), self.watching); self.open(v, Some(t)); self.watching = w; },
            Act::Full => self.full = !self.full,
            Act::Dock => { self.watching = false; self.full = false; }
            Act::Undock => (self.watching, self.settings) = (true, false),
            Act::Close => self.close(),
            Act::Channel => if !self.playing.channel_url.is_empty() { let s = Source::Channel { name: self.playing.channel.clone(), url: self.playing.channel_url.clone() }; self.go(s); },
            Act::Auto => self.store.auto = !self.store.auto,
        }
    }
    fn restart_at(&mut self, speed: f64) {
        // Место берём до смены скорости
        let t = self.position();
        self.speed = speed;
        if self.length().is_some() && self.player.is_some() { self.seek(t); } else { self.restart(); }
    }
    /// Кнопки меню: название, действие, отмечено ли.
    pub fn items(&self) -> Vec<(String, Act, bool)> {
        match self.popup.as_ref().map(|p| &p.kind) {
            Some(Menu::Save(v)) => {
                let mut o: Vec<_> = self.store.lib.lists.iter().map(|l| (l.name.clone(), Act::Keep(l.name.clone()), self.store.has(&l.name, &v.id))).collect();
                o.push(("+ Новый плейлист".into(), Act::NewList, false));
                if !v.channel_url.is_empty() { o.push((format!("{} {}", if self.store.follows(&v.channel_url) { "Отписаться от" } else { "Подписаться на" }, v.channel), Act::Follow(Chan { name: v.channel.clone(), url: v.channel_url.clone(), acc: false }), false)); }
                o
            }
            Some(Menu::Captions) => std::iter::once(("Выключены".to_string(), Act::Caption(None), self.cap.is_none())).chain(self.captions().iter().enumerate().map(|(i, c)| (c.name.clone(), Act::Caption(Some(i)), self.cap == Some(i)))).collect(),
            Some(Menu::Speed) => SPEEDS.iter().map(|&s| (format!("{s}x"), Act::Speed(s), s == self.speed)).collect(),
            _ => vec![],
        }
    }
    fn create_list(&mut self) {
        let n = self.name.trim().to_string();
        let Some(Popup { kind: Menu::Name(v), .. }) = &self.popup else { return };
        let v = v.clone();
        if n.is_empty() { return; }
        self.popup = None;
        if let Some(v) = v { if !self.store.has(&n, &v.id) { self.store.toggle(&n, &v); } }
        else { let n = n.clone(); self.store.edit(|l| if !l.lists.iter().any(|o| o.name == n) { l.lists.push(store::List { name: n, items: vec![] }); }); }
        self.refresh();
        self.tell(format!("Плейлист «{n}» готов"));
    }
    /// Всё, что есть в настройках: группа, строки с названием и пояснением.
    pub fn options(&self) -> Vec<(&'static str, Vec<(Opt, String, String)>)> {
        let row = |o: Opt, a: &str, b: &str| (o, a.to_string(), b.to_string());
        let n = self.store.history.len();
        let forget = if self.sure { row(Opt::Forget, "Точно стереть?", "нажми ещё раз") } else { row(Opt::Forget, "Очистить историю", &if n == 0 { "пусто".into() } else { format!("роликов: {n}") }) };
        let n = self.store.lib.chans.len();
        let leave = if self.sure_all { row(Opt::Unfollow, "Точно отписаться?", "нажми ещё раз") } else { row(Opt::Unfollow, "Отписаться от всех каналов", &if n == 0 { "пусто".into() } else { format!("здесь, не в аккаунте. Каналов: {n}") }) };
        let about = if self.browsers.is_empty() { format!("Положи cookies.txt в {}", yt::dir().display()) } else { "Вход берётся из браузера, ytt только читает. Chrome и Brave куки не отдают".into() };
        vec![
            ("Картинка", vec![row(Opt::Mode, "Вывод видео", ""), row(Opt::Fps60, "60 кадров в секунду", "где они есть, обычно с 720p")]),
            ("Аккаунт YouTube", vec![row(Opt::Account, "Войти через", ""), row(Opt::Note, &about, "")]),
            ("Вкладки вверху", TOPICS.iter().enumerate().map(|(i, t)| row(Opt::Topic(i), t.0, "")).collect()),
            ("Пропускать в роликах (SponsorBlock)", yt::KINDS.iter().enumerate().map(|(i, k)| row(Opt::Skip(i), k.1, k.2)).collect()),
            ("Просмотр", vec![row(Opt::Auto, "Автоплей", "после конца включать следующий"), row(Opt::Resume, "Продолжать с места", "помнить, где остановился")]),
            ("Приватность", vec![row(Opt::Record, "Вести историю", "хранится только на этом компьютере"), row(Opt::Hints, "Подсказки в поиске", "набранное уходит в YouTube до нажатия Enter"), forget, leave]),
        ]
    }
    /// Варианты строки с выбором: название и выбран ли.
    pub fn choices(&self, o: Opt) -> Vec<(String, bool)> {
        match o {
            Opt::Mode => Mode::ALL.iter().map(|m| (m.1.to_string(), m.0 == self.store.mode)).collect(),
            Opt::Account => std::iter::once(("Выкл".to_string(), self.store.account.is_empty())).chain(self.browsers.iter().map(|b| (b.0.clone(), b.1 == self.store.account))).collect(),
            _ => vec![],
        }
    }
    fn pick_option(&mut self, o: Opt, i: usize) {
        self.set_sel = self.opts().iter().position(|&x| x == o).unwrap_or(0);
        (self.sure, self.sure_all) = (false, false);
        match o {
            Opt::Mode => {
                if self.store.mode == Mode::ALL[i].0 { return; }
                let kitty = self.store.mode == Mode::Kitty;
                self.store.mode = Mode::ALL[i].0;
                // Между символами переключаться можно на лету, а между ними и картинками нужны другие данные
                if kitty || self.store.mode == Mode::Kitty {
                    for (_, (s, _)) in std::mem::take(&mut self.thumbs) { if let Some(Shot::Id(n)) = s { self.out.drop_image(n); self.cv.forget(n); } }
                    self.frame = None;
                    self.out.drop_image(VIDEO);
                    self.cv.forget(VIDEO);
                    self.restart();
                }
            }
            Opt::Account => {
                let new = if i == 0 { String::new() } else { self.browsers[i - 1].1.clone() };
                if new == self.store.account { return; }
                self.store.account = new;
                let n = self.store.unfollow(false);
                if n > 0 { self.tell(format!("Убрано каналов аккаунта: {n}")); }
                // Главная теперь другая, грузим её заново
                let h = self.home();
                let s = self.settings;
                self.pages.clear();
                self.push(h);
                self.settings = s;
            }
            _ => {}
        }
        self.store.save();
    }
    fn opts(&self) -> Vec<Opt> { self.options().iter().flat_map(|g| g.1.iter().map(|o| o.0)).filter(|&o| o != Opt::Note).collect() }
    pub fn is_on(&self, o: Opt) -> bool {
        let s = &self.store;
        match o { Opt::Skip(i) => s.skip.iter().any(|k| k == yt::KINDS[i].0), Opt::Auto => s.auto, Opt::Resume => s.resume, Opt::Fps60 => s.fps60, Opt::Record => s.record, Opt::Hints => s.hints, Opt::Topic(i) => s.tabs.iter().any(|t| t == TOPICS[i].0), Opt::Forget | Opt::Unfollow | Opt::Mode | Opt::Account | Opt::Note => false }
    }
    fn set(&mut self, o: Opt) {
        self.set_sel = self.opts().iter().position(|&x| x == o).unwrap_or(0);
        let (sure, sure_all) = (std::mem::take(&mut self.sure), std::mem::take(&mut self.sure_all));
        let s = &mut self.store;
        match o {
            Opt::Skip(i) => {
                let k = yt::KINDS[i].0;
                if s.skip.iter().any(|x| x == k) { s.skip.retain(|x| x != k); } else { s.skip.push(k.into()); }
                if self.player.is_some() { self.ask_skips(); }
            }
            Opt::Topic(i) => { let k = TOPICS[i].0; if s.tabs.iter().any(|x| x == k) { s.tabs.retain(|x| x != k); } else { s.tabs.push(k.into()); } }
            Opt::Mode | Opt::Account => { let c = self.choices(o); let at = c.iter().position(|c| c.1).map_or(0, |i| (i + 1) % c.len()); return self.pick_option(o, at); }
            Opt::Note => {}
            Opt::Unfollow => if sure_all {
                let n = self.store.unfollow(true);
                for p in &mut self.pages { if p.src == Source::Subs { p.list.clear(); p.end = true; } }
                self.tell(format!("Убрано каналов: {n}"));
            } else { self.sure_all = !s.lib.chans.is_empty(); },
            Opt::Auto => s.auto = !s.auto,
            Opt::Resume => s.resume = !s.resume,
            Opt::Record => s.record = !s.record,
            Opt::Hints => s.hints = !s.hints,
            Opt::Fps60 => {
                s.fps60 = !s.fps60;
                self.fps = if s.fps60 { 60.0 } else { 30.0 };
                self.restart();
            }
            Opt::Forget => if sure { s.history.clear(); for p in &mut self.pages { if p.src == Source::History { p.list.clear(); } } } else { self.sure = !s.history.is_empty(); },
        }
        self.store.save();
    }
    fn loud(&mut self, d: f32) {
        if d != 0.0 { self.store.volume = (self.store.volume + d).clamp(0.0, 1.0); self.muted = false; }
        let g = self.gain();
        if let Some(p) = &self.player { p.volume(g); }
    }
    /// Ползунок под мышкой: x начала и ширина лежат в самом действии.
    fn slide(&mut self) {
        let k = |x: i32, w: i32, m: i32| ((m - x) as f64 / (w - 1).max(1) as f64).clamp(0.0, 1.0);
        self.dirty = true;
        match self.drag {
            Some(Act::Seek(x, w)) => if let Some(d) = self.length() { self.seek_to = Some((d * k(x, w, self.mouse.0), Instant::now())); },
            Some(Act::Volume(x, w)) => { self.store.volume = k(x, w, self.mouse.0) as f32; self.muted = false; self.loud(0.0); }
            Some(Act::Scroll(y, h)) => { let to = self.bottom() * k(y, h, self.mouse.1); self.page_mut().to = to; }
            _ => {}
        }
    }
    fn on_mouse(&mut self, k: MouseEventKind, x: i32, y: i32) {
        let moved = (x, y) != self.mouse;
        self.mouse = (x, y);
        if moved { self.keys = false; }
        match k {
            MouseEventKind::Down(MouseButton::Right) => {
                let v = match self.pick() { Some(Act::Play(i)) => self.page().list.get(i).cloned(), Some(Act::PlayNext(i)) => self.next.get(i).cloned(), _ => None };
                if let Some(v) = v { self.act(Act::Open(Menu::Save(v))); }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.keys = false;
                let a = self.pick();
                if !matches!(a, Some(Act::Focus | Act::Hint(_) | Act::None | Act::Clear | Act::Search)) { self.typing = false; self.hints.clear(); self.dirty = true; }
                match a { Some(a @ (Act::Seek(..) | Act::Volume(..) | Act::Scroll(..))) => { self.drag = Some(a); self.slide(); } Some(a) => self.act(a), None => {} }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.drag.is_some() => self.slide(),
            MouseEventKind::Up(_) => if self.drag.take().is_some() { if let Some(s) = &mut self.seek_to { s.1 = Instant::now() - Duration::from_secs(1); } self.dirty = true; },
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let d = if k == MouseEventKind::ScrollUp { -1 } else { 1 };
                if let Some(p) = &mut self.popup { p.sel = (p.sel as i32 + d).max(0) as usize; }
                else if (!self.watching || self.settings) && self.mouse.0 < self.left() && self.mouse.1 > 2 { self.side_scroll += 2 * d; }
                else if matches!(self.pick(), Some(Act::Volume(..) | Act::Mute)) || self.full { self.loud(-0.05 * d as f32); }
                else if self.settings { self.set_scroll += 2 * d; }
                else if self.watching { if self.next_area.has(self.mouse) { self.next_scroll += 3 * d; } else { self.loud(-0.05 * d as f32); } }
                else { self.keys = false; self.scroll(6.0 * d as f64); }
                self.dirty = true;
            }
            _ => {}
        }
        // Полоса перемотки показывает время под мышкой, остальным хватает смены подсветки
        if moved && (self.pick() != self.hover || matches!(self.hover, Some(Act::Seek(..)))) { self.hover = self.pick(); self.dirty = true; }
    }
    fn key(&mut self, c: KeyCode, m: KeyModifiers) {
        if m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::ALT) {
            if let KeyCode::Char(c) = c { match latin(c) { 'c' | 'q' => self.quit = true, 'u' if self.typing => self.act(Act::Clear), _ => {} } return; }
        }
        if self.popup.is_some() { return self.key_popup(c); }
        if c == KeyCode::F(3) { return self.act(Act::Side); }
        if c == KeyCode::F(2) { return self.act(Act::Settings); }
        if self.typing { self.key_typing(c) } else if self.settings { self.key_settings(c) } else if self.watching { self.key_watch(c) } else { self.key_browse(c) }
    }
    fn key_popup(&mut self, c: KeyCode) {
        let items = self.items();
        let p = self.popup.as_mut().unwrap();
        if let Menu::Name(_) = p.kind {
            match c {
                KeyCode::Char(c) if self.name.chars().count() < 40 => self.name.push(c),
                KeyCode::Backspace => { self.name.pop(); }
                KeyCode::Enter => self.create_list(),
                KeyCode::Esc => self.popup = None,
                _ => {}
            }
            return;
        }
        match c {
            KeyCode::Up => p.sel = p.sel.saturating_sub(1),
            KeyCode::Down => p.sel = (p.sel + 1).min(items.len().saturating_sub(1)),
            KeyCode::Enter | KeyCode::Char(' ') => if let Some(i) = items.get(p.sel) { self.act(i.1.clone()); },
            KeyCode::Esc | KeyCode::Backspace => self.popup = None,
            _ => {}
        }
    }
    fn key_typing(&mut self, c: KeyCode) {
        let n = self.hints.len();
        match c {
            KeyCode::Char(c) => { self.query.insert(self.cursor, c); self.cursor += 1; self.ask = Some(Instant::now()); self.hint = None; }
            KeyCode::Backspace if self.cursor > 0 => { self.cursor -= 1; self.query.remove(self.cursor); self.ask = Some(Instant::now()); self.hint = None; }
            KeyCode::Delete if self.cursor < self.query.len() => { self.query.remove(self.cursor); self.ask = Some(Instant::now()); self.hint = None; }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.query.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.query.len(),
            KeyCode::Down if n > 0 => self.hint = Some(self.hint.map_or(0, |h| (h + 1) % n)),
            KeyCode::Up if n > 0 => self.hint = Some(self.hint.map_or(n - 1, |h| (h + n - 1) % n)),
            KeyCode::Enter => match self.hint { Some(h) => self.act(Act::Hint(h)), None => self.submit() },
            KeyCode::Esc | KeyCode::Tab | KeyCode::Down => { self.typing = false; self.ask = None; self.hints.clear(); self.keys = true; }
            _ => {}
        }
    }
    fn key_settings(&mut self, c: KeyCode) {
        let o = self.opts();
        self.keys = true;
        match c {
            KeyCode::Up => { self.set_sel = self.set_sel.saturating_sub(1); (self.sure, self.sure_all) = (false, false); }
            KeyCode::Down => { self.set_sel = (self.set_sel + 1).min(o.len() - 1); (self.sure, self.sure_all) = (false, false); }
            KeyCode::Enter | KeyCode::Char(' ') => self.act(Act::Set(o[self.set_sel])),
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Tab => self.settings = false,
            KeyCode::Char('/') => self.act(Act::Focus),
            _ => {}
        }
    }
    fn key_browse(&mut self, c: KeyCode) {
        let cols = self.card().0 as i32;
        match c {
            KeyCode::Left => self.select(-1),
            KeyCode::Right => self.select(1),
            KeyCode::Up if self.keys && (self.page().sel as i32) < cols => self.act(Act::Focus),
            KeyCode::Up => self.select(-cols),
            KeyCode::Down => self.select(if self.keys { cols } else { 0 }),
            KeyCode::PageUp => self.scroll(-self.view_h as f64),
            KeyCode::PageDown => self.scroll(self.view_h as f64),
            KeyCode::Home => self.scroll(-1e9),
            KeyCode::End => self.scroll(1e9),
            KeyCode::Enter => { let s = self.page().sel; self.act(Act::Play(s)) }
            KeyCode::Insert | KeyCode::Char('+') => if let Some(v) = self.page().list.get(self.page().sel).cloned() { self.keys = true; self.act(Act::Open(Menu::Save(v))); },
            KeyCode::Tab if self.active() => self.watching = true,
            KeyCode::Char(' ') if self.active() => self.act(Act::Pause),
            KeyCode::Char('/') | KeyCode::Tab => self.act(Act::Focus),
            // Просто начал печатать: значит, ищет
            KeyCode::Char(c) if c != ' ' => { self.set_query(""); self.typing = true; self.key_typing(KeyCode::Char(c)); }
            KeyCode::Backspace => self.act(Act::Back),
            KeyCode::Esc => if self.pages.len() > 1 { self.act(Act::Back) } else { self.quit = true },
            _ => {}
        }
    }
    fn key_watch(&mut self, c: KeyCode) {
        let c = if let KeyCode::Char(x) = c { KeyCode::Char(latin(x)) } else { c };
        match c {
            KeyCode::Esc | KeyCode::Char('q') if self.full => self.full = false,
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Tab | KeyCode::Backspace => self.act(Act::Dock),
            KeyCode::Char(' ' | 'k') | KeyCode::Enter => self.act(Act::Pause),
            KeyCode::Char('f') => self.act(Act::Full),
            KeyCode::Char('s') => self.act(Act::Settings),
            KeyCode::Char('u') => self.act(Act::Unskip),
            KeyCode::Char('m') => self.act(Act::Mute),
            KeyCode::Char('a') => self.act(Act::Audio),
            KeyCode::Char('c') => self.act(Act::Open(Menu::Captions)),
            KeyCode::Char('v') => self.act(Act::Open(Menu::Speed)),
            KeyCode::Char('l') => { let v = self.playing.clone(); self.act(Act::Open(Menu::Save(v))); }
            KeyCode::Char('n') => self.act(Act::Next),
            KeyCode::Char('p') => self.act(Act::Prev),
            KeyCode::Char('/') => self.act(Act::Focus),
            KeyCode::Up => self.loud(0.05),
            KeyCode::Down => self.loud(-0.05),
            KeyCode::Left => self.nudge(-5.0),
            KeyCode::Right => self.nudge(5.0),
            KeyCode::PageUp => self.nudge(60.0),
            KeyCode::PageDown => self.nudge(-60.0),
            KeyCode::Char(s @ ('+' | '=' | '-')) => {
                let i = QUALITY.iter().position(|&q| q == self.store.quality).unwrap_or(2);
                self.act(Act::Quality(QUALITY[if s == '-' { i.saturating_sub(1) } else { (i + 1).min(QUALITY.len() - 1) }]));
            }
            KeyCode::Char(d @ '0'..='9') => if let Some(l) = self.length() { self.seek_to = Some((l * (d as u8 - b'0') as f64 / 10.0, Instant::now())); },
            _ => {}
        }
    }
}
