//! Настройки и своя библиотека: история, подписки, плейлисты. Лежат только на этом компьютере.
use crate::yt::{Video, dir};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Kitty, Blocks, Ascii }
impl Mode {
    pub const ALL: [(Mode, &str); 3] = [(Mode::Kitty, "Kitty"), (Mode::Blocks, "Блоки"), (Mode::Ascii, "ASCII")];
    pub fn name(self) -> &'static str { Self::ALL.iter().find(|m| m.0 == self).unwrap().1 }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Chan { pub name: String, pub url: String, pub acc: bool } // acc: перенесён из аккаунта и уйдёт вместе с ним
#[derive(Clone, PartialEq, Debug, Default)]
pub struct List { pub name: String, pub items: Vec<Video> }
/// Меняется редко и терять обидно, поэтому отдельно от настроек. Первый список всегда «Смотреть позже».
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Library { pub lists: Vec<List>, pub chans: Vec<Chan> }
pub const LATER: &str = "Смотреть позже";

pub struct Store {
    pub volume: f32, pub quality: u32, pub auto: bool, pub skip: Vec<String>, pub fps60: bool, pub resume: bool, pub record: bool, pub hints: bool,
    pub mode: Mode, pub tabs: Vec<String>, pub side: bool, pub caps: String, pub account: String, pub history: Vec<Video>, pub lib: Library,
}
fn read(name: &str) -> Value {
    let p = dir().join(name);
    let Ok(d) = std::fs::read(&p) else { return Value::Null };
    serde_json::from_slice(&d).unwrap_or_else(|_| {
        // Испорченный файл откладываем, а не затираем
        let _ = std::fs::rename(&p, p.with_extension("broken.json"));
        Value::Null
    })
}
fn write(name: &str, v: Value) {
    let (p, tmp) = (dir().join(name), dir().join(format!("{name}.{}", std::process::id())));
    if std::fs::write(&tmp, v.to_string()).is_ok() && std::fs::rename(&tmp, p).is_err() { let _ = std::fs::remove_file(tmp); }
}
fn text(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").into() }
fn strings(v: &Value) -> Option<Vec<String>> { Some(v.as_array()?.iter().filter_map(|s| s.as_str().map(Into::into)).collect()) }
fn videos(v: &Value) -> Vec<Video> {
    v.as_array().into_iter().flatten().map(|v| Video { id: text(v, "id"), url: text(v, "url"), title: text(v, "title"), channel: text(v, "channel"), channel_url: text(v, "channel_url"),
        secs: v["secs"].as_f64(), views: v["views"].as_u64(), at: v["at"].as_f64().unwrap_or(0.0), date: v["date"].as_f64().unwrap_or(0.0) }).collect()
}
fn pack(v: &[Video]) -> Vec<Value> {
    v.iter().map(|v| json!({"id": v.id, "url": v.url, "title": v.title, "channel": v.channel, "channel_url": v.channel_url, "secs": v.secs, "views": v.views, "at": v.at, "date": v.date})).collect()
}
impl Library {
    fn load() -> Library {
        let j = read("library.json");
        let mut l = Library {
            lists: j["lists"].as_array().into_iter().flatten().map(|l| List { name: text(l, "name"), items: videos(&l["items"]) }).collect(),
            chans: j["channels"].as_array().into_iter().flatten().map(|c| Chan { name: text(c, "name"), url: text(c, "url"), acc: c["acc"] == true }).collect(),
        };
        if l.lists.first().is_none_or(|f| f.name != LATER) { l.lists.insert(0, List { name: LATER.into(), items: vec![] }); }
        l
    }
}
impl Store {
    pub fn load() -> Store {
        let j = read("state.json");
        let yes = |k: &str, d: bool| j[k].as_bool().unwrap_or(d);
        Store {
            volume: j["volume"].as_f64().map_or(0.8, |v| v.clamp(0.0, 1.0) as f32),
            quality: j["quality"].as_u64().map(|q| q as u32).filter(|q| crate::QUALITY.contains(q)).unwrap_or(480),
            auto: yes("auto", true), fps60: yes("fps60", false), resume: yes("resume", true), record: yes("record", true), hints: yes("hints", true), side: yes("side", true),
            skip: strings(&j["skip"]).unwrap_or(vec!["sponsor".into()]), tabs: strings(&j["tabs"]).unwrap_or(vec!["Музыка".into()]),
            mode: Mode::ALL.iter().find(|m| j["mode"] == m.1).map_or(Mode::Kitty, |m| m.0),
            caps: text(&j, "caps"), account: text(&j, "account"), history: videos(&j["history"]), lib: Library::load(),
        }
    }
    pub fn save(&self) {
        write("state.json", json!({"volume": self.volume, "quality": self.quality, "auto": self.auto, "skip": self.skip, "fps60": self.fps60, "resume": self.resume, "record": self.record, "hints": self.hints,
            "side": self.side, "mode": self.mode.name(), "tabs": self.tabs, "caps": self.caps, "account": self.account, "history": pack(&self.history)}));
    }
    /// Сначала перечитываем: вдруг библиотеку меняли из соседнего окна.
    pub fn edit(&mut self, f: impl FnOnce(&mut Library)) {
        self.lib = Library::load();
        f(&mut self.lib);
        let l: Vec<Value> = self.lib.lists.iter().map(|l| json!({"name": l.name, "items": pack(&l.items)})).collect();
        let c: Vec<Value> = self.lib.chans.iter().map(|c| json!({"name": c.name, "url": c.url, "acc": c.acc})).collect();
        write("library.json", json!({"lists": l, "channels": c}));
    }
    pub fn watched(&mut self, v: &Video, at: f64) {
        if v.id.is_empty() || !self.record { return; }
        self.history.retain(|h| h.id != v.id);
        self.history.insert(0, Video { at, ..v.clone() });
        self.history.truncate(200);
    }
    /// С какого места продолжить. Начало и самый конец не в счёт.
    pub fn resume_at(&self, id: &str) -> f64 {
        if !self.resume { return 0.0; }
        self.history.iter().find(|h| h.id == id).filter(|h| h.at > 10.0 && h.secs.is_some_and(|d| h.at < d * 0.95)).map_or(0.0, |h| h.at)
    }
    pub fn list(&self, name: &str) -> Option<&List> { self.lib.lists.iter().find(|l| l.name == name) }
    pub fn has(&self, list: &str, id: &str) -> bool { self.list(list).is_some_and(|l| l.items.iter().any(|v| v.id == id)) }
    /// Положить в список или убрать, если уже там.
    pub fn toggle(&mut self, list: &str, v: &Video) -> bool {
        let had = self.has(list, &v.id);
        self.edit(|l| {
            if !l.lists.iter().any(|l| l.name == list) { l.lists.push(List { name: list.into(), items: vec![] }); }
            let l = l.lists.iter_mut().find(|l| l.name == list).unwrap();
            l.items.retain(|i| i.id != v.id);
            if !had { l.items.push(v.clone()); }
        });
        !had
    }
    /// Убрать каналы: все или только перенесённые из аккаунта. Сколько убрали.
    pub fn unfollow(&mut self, all: bool) -> usize {
        let n = self.lib.chans.len();
        if !all && !self.lib.chans.iter().any(|c| c.acc) { return 0; }
        self.edit(|l| l.chans.retain(|c| !all && !c.acc));
        n.saturating_sub(self.lib.chans.len())
    }
    pub fn follows(&self, url: &str) -> bool { self.lib.chans.iter().any(|c| c.url == url) }
    pub fn follow(&mut self, add: Vec<Chan>) {
        self.edit(|l| {
            for c in add { if !c.url.is_empty() && !l.chans.iter().any(|o| o.url == c.url) { l.chans.push(c); } }
            l.chans.sort_by_key(|c| c.name.to_lowercase());
        });
    }
}
