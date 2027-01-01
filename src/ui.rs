//! Отрисовка. Каждый раз рисуется весь экран, разницу считает холст. Кликабельные места складываются в hots.
use crate::canvas::{Rect, Rgb, Style, wrap};
use crate::yt::{Source, Video};
use crate::*;

pub const RED: Rgb = (255, 64, 80);
const GREEN: Rgb = (90, 210, 120);
const DIM: Rgb = (145, 145, 155);
const EDGE: Rgb = (75, 75, 85);
const CHIP: Rgb = (42, 42, 50);
const HOVER: Rgb = (72, 72, 84);
const WHITE: Rgb = (240, 240, 245);
const BLACK: Rgb = (15, 15, 18);
fn fg(c: Rgb) -> Style { Style { fg: Some(c), ..Default::default() } }
fn bold() -> Style { Style { bold: true, ..Default::default() } }

pub fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
fn width(s: &str) -> i32 { s.chars().map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) as i32).sum() }
fn ago(date: f64) -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) - date;
    let d = (s / 86400.0) as u64;
    match d { 0 if s < 3600.0 => "только что".into(), 0 => format!("{} ч назад", (s / 3600.0) as u64), 1..31 => format!("{d} дн. назад"), 31..365 => format!("{} мес. назад", d / 30), _ => format!("{} г. назад", d / 365) }
}
fn views(n: u64) -> String {
    match n { 0..1000 => format!("{n} просм."), 1000..1_000_000 => format!("{} тыс.", n / 1000), 1_000_000..1_000_000_000 => format!("{:.1} млн", n as f64 / 1e6), _ => format!("{:.1} млрд", n as f64 / 1e9) }
}
fn about(v: &Video) -> String {
    // В быстрой ленте канала длины нет, зато есть дата
    let mut i = vec![];
    match v.secs { Some(s) => i.push(clock(s)), None if v.date == 0.0 => i.push("эфир".into()), None => {} }
    if let Some(n) = v.views { i.push(views(n)); }
    if v.date > 0.0 { i.push(ago(v.date)); }
    i.join(" · ")
}
fn spinner() -> &'static str {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][(t / 80 % 10) as usize]
}

impl App {
    pub fn draw(&mut self) {
        let size = crossterm::terminal::size().unwrap_or((80, 24));
        self.cv.begin(size.0 as i32, size.1 as i32, &mut self.out);
        self.hots.clear();
        self.tick += 1;
        if self.cv.w < 50 || self.cv.h < 16 {
            self.cv.line(0, 0, self.cv.w, "Окно маловато", fg(DIM));
        } else if self.settings {
            self.settings();
        } else if self.watching {
            self.watch();
        } else {
            self.browse();
        }
        self.menu();
        self.cv.finish(&mut self.out);
        let h = self.pick();
        if h != self.hover { self.hover = h; self.dirty = true; }
    }
    pub fn pick(&self) -> Option<Act> { self.hots.iter().rev().find(|h| h.0.has(self.mouse)).map(|h| h.1.clone()) }
    fn hot(&mut self, r: Rect, a: Act) -> bool { let on = self.hover.as_ref() == Some(&a); self.hots.push((r, a)); on }
    fn button(&mut self, x: i32, y: i32, s: &str, a: Act, active: bool) -> i32 {
        let s = format!(" {s} ");
        let w = width(&s);
        let on = self.hot(Rect::new(x, y, w, 1), a);
        let st = if active { Style { fg: Some(BLACK), bg: Some(WHITE), bold: true } } else { Style { fg: Some(WHITE), bg: Some(if on { HOVER } else { CHIP }), bold: on } };
        self.cv.text(x, y, &s, st);
        x + w + 1
    }

    // ---- верх

    fn header(&mut self) {
        let w = self.cv.w;
        if !self.watching || self.settings { self.button(1, 1, "≡", Act::Side, self.left() > 0); }
        self.cv.text(5, 1, " ▶ ", Style { fg: Some(WHITE), bg: Some(RED), bold: true });
        self.cv.text(9, 1, "ytt", bold());
        self.hot(Rect::new(5, 0, 8, 3), Act::Home);
        let bw = (w - 46).clamp(20, 80);
        let bx = ((w - bw) / 2 - 2).max(14);
        let r = Rect::new(bx, 0, bw, 3);
        let on = self.hot(r, Act::Focus);
        self.cv.frame(r, fg(if self.typing { RED } else if on { WHITE } else { EDGE }));
        let room = bw as usize - 8;
        let skip = (self.cursor + 1).saturating_sub(room);
        let q: String = self.query[skip..].iter().collect();
        if q.is_empty() { self.cv.line(bx + 2, 1, room as i32, "Поиск или ссылка", fg(DIM)); } else { self.cv.line(bx + 2, 1, room as i32, &q, Style::default()); }
        if self.typing {
            let n: usize = self.query[skip..self.cursor].iter().map(|&c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).sum();
            self.cv.cursor = Some((bx + 2 + n as i32, 1));
        }
        if !self.query.is_empty() {
            let on = self.hot(Rect::new(bx + bw - 5, 1, 3, 1), Act::Clear);
            self.cv.text(bx + bw - 4, 1, "✕", fg(if on { WHITE } else { DIM }));
        }
        if bx + bw + 9 < w { self.button(bx + bw + 1, 1, "Найти", Act::Search, false); }
        if bx + bw + 22 <= w { self.button(w - 12, 1, "Настройки", Act::Settings, self.settings); }
    }
    /// Подсказки поверх всего.
    fn dropdown(&mut self) {
        if !self.typing || self.hints.is_empty() { return; }
        let Some(b) = self.hots.iter().find(|h| h.1 == Act::Focus).map(|h| h.0) else { return };
        let r = Rect::new(b.x, 3, b.w, (self.hints.len() as i32 + 2).min(self.cv.h - 3));
        self.cv.cover(r, if_video(self.player.as_ref()));
        self.cv.fill(r, None);
        self.cv.frame(r, fg(EDGE));
        self.hots.push((r, Act::None));
        for (i, s) in self.hints.clone().into_iter().enumerate().take(r.h as usize - 2) {
            let l = Rect::new(r.x + 1, r.y + 1 + i as i32, r.w - 2, 1);
            if self.hot(l, Act::Hint(i)) || self.hint == Some(i) { self.cv.fill(l, Some(HOVER)); }
            self.cv.line(l.x + 1, l.y, l.w - 2, &s, Style::default());
        }
    }

    // ---- сетка

    fn browse(&mut self) {
        let (w, h) = (self.cv.w, self.cv.h);
        self.header();
        let l = self.left();
        let mut x = l + 2;
        if self.pages.len() > 1 { x = self.button(x, 3, "‹ Назад", Act::Back, false); }
        let src = self.page().src.clone();
        let home = matches!(&src, Source::Home(_)) || matches!(&src, Source::Feed { url, .. } if url == RECOMMENDED);
        let mut tabs = vec![("Главная", Act::Home, home)];
        for (n, s) in [("Подписки", Source::Subs), (LATER, Source::List(LATER.into())), ("История", Source::History)] { let on = s == src; tabs.push((n, Act::Go(s), on)); }
        for t in TOPICS { if self.store.tabs.iter().any(|n| n == t.0) { let s = Source::Search(t.1.into()); let on = s == src; tabs.push((t.0, Act::Go(s), on)); } }
        for (n, a, on) in tabs {
            if x + width(n) + 2 > w { break; }
            x = self.button(x, 3, n, a, on);
        }
        let dock = if self.active() { 7 } else { 0 };
        let area = Rect::new(l, 5, w - l, h - 5 - dock);
        let title = match &src {
            Source::Channel { name, url } => { let c = Chan { name: name.clone(), url: url.clone(), acc: false }; Some((format!("Канал: {name}"), Some((if self.store.follows(url) { "Отписаться" } else { "Подписаться" }, Act::Follow(c))))) }
            Source::List(n) if n != LATER => Some((format!("Плейлист: {n}"), Some((if self.sure { "Точно удалить?" } else { "Удалить" }, Act::DropList(n.clone()))))),
            Source::Feed { name, url } if url != RECOMMENDED => Some((format!("Аккаунт: {name}"), None)),
            _ => None,
        };
        if let Some((s, b)) = title {
            let n = width(&s).min(area.w - 24);
            self.cv.line(l + 2, 4, n, &s, bold());
            if let Some((t, a)) = b { self.button(l + 4 + n, 4, t, a, false); }
        }
        self.grid(area);
        if dock > 0 { self.dock(Rect::new(1, h - dock, w - 2, dock)); }
        self.sidebar(h - dock);
        self.toast();
        self.dropdown();
    }
    fn settings(&mut self) {
        let (w, h, l) = (self.cv.w, self.cv.h, self.left());
        self.header();
        let x = self.button(l + 2, 3, "‹ Назад", Act::Back, false);
        self.cv.text(x + 1, 3, "Настройки", bold());
        let dock = if self.active() { 7 } else { 0 };
        let a = Rect::new(l, 5, w - l, h - 5 - dock);
        let bw = (a.w - 4).min(86);
        let x = a.x + (a.w - bw) / 2;
        let groups = self.options();
        // Строки: рамка группы, пункты, рамка, пустая
        let total: i32 = groups.iter().map(|g| g.1.len() as i32 + 3).sum::<i32>() - 1;
        if self.keys {
            let (mut y, mut n, mut at) = (0, 0, 0);
            for g in &groups {
                for (i, o) in g.1.iter().enumerate() { if o.0 == Opt::Note { continue; } if n == self.set_sel { at = y + 1 + i as i32; } n += 1; }
                y += g.1.len() as i32 + 3;
            }
            self.set_scroll = self.set_scroll.min(at - 1).max(at + 2 - a.h);
        }
        self.set_scroll = self.set_scroll.clamp(0, (total - a.h).max(0));
        self.cv.clip(a);
        let (mut y, mut n) = (a.y - self.set_scroll, 0);
        for (name, list) in groups {
            let count = list.len() as i32;
            self.cv.frame(Rect::new(x, y, bw, count + 2), fg(EDGE));
            self.cv.text(x + 2, y, &format!(" {name} "), bold());
            for (i, (o, t, d)) in list.into_iter().enumerate() {
                let r = Rect::new(x + 1, y + 1 + i as i32, bw - 2, 1);
                if o == Opt::Note { self.cv.line(r.x + 6, r.y, r.w - 7, &t, fg(DIM)); continue; }
                let v = r.clip(a);
                let hover = self.hot(v, Act::Set(o));
                let hot = if self.keys { self.set_sel == n } else { hover };
                n += 1;
                if hot { self.cv.fill(r, Some(HOVER)); }
                let on = self.is_on(o);
                let pick = self.choices(o);
                if matches!(o, Opt::Forget | Opt::Unfollow) { self.cv.text(r.x + 2, r.y, "✕", fg(RED)); }
                else if pick.is_empty() { self.cv.text(r.x + 1, r.y, if on { " ━● " } else { " ●─ " }, fg(if on { RED } else { DIM })); }
                self.cv.line(r.x + 6, r.y, 28.min(r.w - 7), &t, if on || hot { bold() } else { Style::default() });
                self.cv.line(r.x + 35, r.y, r.w - 36, &d, fg(DIM));
                if v.h > 0 { let mut x = r.x + 35; for (i, (s, on)) in pick.iter().enumerate() { x = self.button(x, r.y, s, Act::Pick(o, i), *on); } }
            }
            y += count + 3;
        }
        self.cv.unclip();
        if dock > 0 { self.dock(Rect::new(1, h - dock, w - 2, dock)); }
        self.sidebar(h - dock);
        self.toast();
        self.dropdown();
    }

    // ---- левая панель

    /// Сколько столбцов она занимает.
    pub fn left(&self) -> i32 { if self.store.side && self.cv.w >= 80 { 27 } else { 0 } }
    fn sidebar(&mut self, bottom: i32) {
        let w = self.left();
        if w == 0 { return; }
        self.ask_lists();
        let src = self.page().src.clone();
        let here = |s: &Source| !self.settings && *s == src;
        let home = matches!(&src, Source::Home(_)) || matches!(&src, Source::Feed { url, .. } if url == RECOMMENDED);
        // Название, число справа, действие, выбрано ли. Без действия это заголовок
        let mut rows: Vec<(String, String, Option<Act>, bool)> = vec![("Главная".into(), String::new(), Some(Act::Home), home && !self.settings)];
        let mut go = |name: &str, n: usize, s: Source| { let on = here(&s); rows.push((name.into(), if n > 0 { n.to_string() } else { String::new() }, Some(Act::Go(s)), on)); };
        go("Подписки", 0, Source::Subs);
        go("История", 0, Source::History);
        go(LATER, self.store.list(LATER).map_or(0, |l| l.items.len()), Source::List(LATER.into()));
        let head = |s: &str| (s.to_string(), String::new(), None, false);
        rows.push(head("Плейлисты"));
        for l in self.store.lib.lists.iter().skip(1) { let s = Source::List(l.name.clone()); let on = here(&s); rows.push((l.name.clone(), l.items.len().to_string(), Some(Act::Go(s)), on)); }
        rows.push(("+ Новый плейлист".into(), String::new(), Some(Act::Open(Menu::Name(None))), false));
        if !self.store.account.is_empty() {
            rows.push(head("Аккаунт YouTube"));
            let own = [("Новое из подписок", ":ytsubs"), ("Смотреть позже", "https://www.youtube.com/playlist?list=WL"), ("Понравившиеся", "https://www.youtube.com/playlist?list=LL")].map(|l| (l.0.to_string(), l.1.to_string()));
            for (name, url) in own.into_iter().chain(self.acc_lists.iter().cloned()) { let s = Source::Feed { name: name.clone(), url }; let on = here(&s); rows.push((name, String::new(), Some(Act::Go(s)), on)); }
            rows.push(("↓ Перенести подписки".into(), String::new(), Some(Act::Import), false));
        }
        rows.push(head("Каналы"));
        for c in &self.store.lib.chans { let s = Source::Channel { name: c.name.clone(), url: c.url.clone() }; let on = here(&s); rows.push((c.name.clone(), String::new(), Some(Act::Go(s)), on)); }
        if self.store.lib.chans.is_empty() { rows.push(("  пока никого".into(), String::new(), None, false)); }
        let a = Rect::new(0, 3, w - 1, bottom - 3);
        self.side_scroll = self.side_scroll.clamp(0, (rows.iter().map(|r| 1 + (r.2.is_none() && !r.0.starts_with(' ')) as i32).sum::<i32>() - a.h).max(0));
        for y in a.y..a.y + a.h { self.cv.text(w - 1, y, "│", fg(EDGE)); }
        self.cv.clip(a);
        let mut y = a.y - self.side_scroll;
        for (name, n, act, on) in rows {
            let r = Rect::new(1, y, w - 3, 1);
            match act {
                None if name.starts_with(' ') => self.cv.line(r.x + 1, y, r.w - 2, name.trim(), fg(DIM)),
                None => { y += 1; self.cv.line(r.x + 1, y, r.w - 2, &name, fg(DIM)); }
                Some(act) => {
                    let hot = self.hot(r.clip(a), act);
                    if hot || on { self.cv.fill(r, Some(if hot { HOVER } else { CHIP })); }
                    if on { self.cv.text(r.x, y, "▌", fg(RED)); }
                    let k = n.len() as i32;
                    self.cv.line(r.x + 1, y, r.w - 3 - k, &name, if on { bold() } else { Style::default() });
                    self.cv.text(r.x + r.w - 1 - k, y, &n, fg(DIM));
                }
            }
            y += 1;
        }
        self.cv.unclip();
    }

    // ---- всплывающее

    fn toast(&mut self) {
        // Про пропуски пишет сам плеер, здесь только остальное
        let Some((s, None, _)) = self.note.clone() else { return };
        if self.watching { return; }
        let n = (width(&s) + 2).min(self.cv.w - 4);
        let r = Rect::new(self.cv.w - n - 2, 4, n, 1);
        self.cv.line(r.x, r.y, r.w, &format!(" {s} "), Style { fg: Some(BLACK), bg: Some(GREEN), bold: false });
    }
    fn menu(&mut self) {
        let Some(p) = &self.popup else { return };
        let (at, kind, mut sel) = (p.at, p.kind.clone(), p.sel);
        let (w, h) = (self.cv.w, self.cv.h);
        self.hots.push((Rect::new(0, 0, w, h), Act::Shut));
        let items = self.items();
        sel = sel.min(items.len().saturating_sub(1));
        if let Some(p) = &mut self.popup { p.sel = sel; }
        let name = matches!(kind, Menu::Name(_));
        let title = match kind { Menu::Save(_) => "Сохранить", Menu::Captions => "Субтитры", Menu::Speed => "Скорость", Menu::Name(_) => "Новый плейлист" };
        let bw = if name { 46 } else { items.iter().map(|i| width(&i.0) + 6).max().unwrap_or(0).clamp(22, 46) };
        let bh = if name { 3 } else { (items.len() as i32 + 2).min(h - 2) };
        // У мыши, а если звали клавишей, посередине
        let (x, y) = if at.0 < 0 || name || self.keys { ((w - bw) / 2, (h - bh) / 2) } else { (at.0, at.1 + 1) };
        let r = Rect::new(x.clamp(0, (w - bw).max(0)), y.clamp(0, (h - bh).max(0)), bw, bh);
        self.cv.cover(r, if_video(self.player.as_ref()));
        self.cv.fill(r, Some((24, 24, 29)));
        self.cv.frame(r, fg(EDGE));
        self.cv.text(r.x + 2, r.y, &format!(" {title} "), bold());
        self.hots.push((r, Act::None));
        if name {
            let room = (bw - 5) as usize;
            let n = self.name.chars().count();
            let s: String = self.name.chars().skip((n + 1).saturating_sub(room)).collect();
            self.cv.line(r.x + 2, r.y + 1, bw - 4, if s.is_empty() { "Название и Enter" } else { &s }, if s.is_empty() { fg(DIM) } else { Style::default() });
            self.cv.cursor = Some((r.x + 2 + width(&s), r.y + 1));
            return;
        }
        let rows = (bh - 2) as usize;
        let first = sel.saturating_sub(rows - 1);
        for (k, (s, act, on)) in items.into_iter().enumerate().skip(first).take(rows) {
            let l = Rect::new(r.x + 1, r.y + 1 + (k - first) as i32, bw - 2, 1);
            if self.hot(l, act) || (self.keys && k == sel) { self.cv.fill(l, Some(HOVER)); }
            if on { self.cv.text(l.x + 1, l.y, "✓", fg(RED)); }
            self.cv.line(l.x + 3, l.y, l.w - 4, &s, if on { bold() } else { Style::default() });
        }
    }
    /// Что пропустили, и кнопка вернуться.
    fn notice(&mut self, x: i32, y: i32) {
        let Some((s, ..)) = self.note.clone() else { return };
        let x = self.cv.text(x, y, &s, fg(GREEN));
        if self.note.as_ref().is_some_and(|n| n.1.is_some()) { self.button(x + 1, y, "Вернуть", Act::Unskip, false); }
    }
    /// Столбцов и размеры карточки: (колонок, ширина, строк превью, высота карточки).
    pub fn card(&self) -> (usize, i32, i32, i32) {
        let w = self.cv.w - self.left() - 3;
        let n = (w / 36).max(1);
        let cw = w / n - 1;
        let th = (((cw - 2) as f64 * self.cell * 9.0 / 16.0).round() as i32).max(3);
        (n as usize, cw, th, th + 6)
    }
    fn grid(&mut self, area: Rect) {
        let (n, cw, th, ch) = self.card();
        self.view_h = area.h;
        let p = self.page();
        let (len, loading, err, own) = (p.list.len(), p.loading, p.err.clone(), match &p.src { Source::History => "Здесь появится то, что ты смотрел", Source::Subs => "Подпишись на каналы: кнопка «+» на карточке или «Подписаться» под видео", Source::List(_) => "Пусто. Добавить видео: кнопка «+» на карточке", _ => "" });
        let scroll = p.scroll.round() as i32;
        self.cv.clip(area);
        if len == 0 {
            let s = if loading { format!("{} Загружаю", spinner()) } else if !err.is_empty() { err } else if !own.is_empty() { own.into() } else { "Ничего не нашлось".into() };
            self.cv.line(area.x + (area.w - width(&s)).max(4) / 2, area.y + area.h / 2, area.w - 4, &s, fg(DIM));
            self.cv.unclip();
            return;
        }
        let first = (scroll / ch) as usize * n;
        for i in first..len {
            let y = area.y + (i / n) as i32 * ch - scroll;
            if y >= area.y + area.h { break; }
            let r = Rect::new(area.x + 2 + (i % n) as i32 * (cw + 1), y, cw, ch);
            let v = self.page().list[i].clone();
            let hover = self.hot(r.clip(area), Act::Play(i));
            let on = if self.keys { self.page().sel == i && !self.typing } else { hover };
            self.cv.frame(r, fg(if on { RED } else { EDGE }));
            self.picture(&v, Rect::new(r.x + 1, y + 1, cw - 2, th));
            let plus = Rect::new(r.x + cw - 5, y, 3, 1).clip(area);
            if plus.h > 0 { let on = self.hot(plus, Act::Open(Menu::Save(v.clone()))); self.cv.text(plus.x, y, " + ", Style { fg: Some(WHITE), bg: Some(if on { RED } else { CHIP }), bold: true }); }
            let t = wrap(&v.title, cw as usize - 4, 2);
            for (k, s) in t.iter().enumerate() { self.cv.line(r.x + 2, y + 1 + th + k as i32, cw - 4, s, if on { bold() } else { Style::default() }); }
            self.cv.line(r.x + 2, y + 3 + th, cw - 4, &v.channel, fg(DIM));
            let info = about(&v);
            self.cv.line(r.x + 2, y + 4 + th, cw - 4, &info, fg(DIM));
            if let (Some(h), Some(d)) = (self.store.history.iter().find(|h| h.id == v.id), v.secs) {
                let room = cw - 5 - info.chars().count() as i32;
                if room >= 6 { self.bar(r.x + cw - 2 - room, y + 4 + th, room, h.at / d, false); }
            }
        }
        if loading { self.cv.line(area.x + 2, area.y + area.h - 1, 20, &format!("{} Ещё…", spinner()), fg(RED)); }
        // Полоса прокрутки
        let total = len.div_ceil(n) as i32 * ch;
        if total > area.h {
            let k = (area.h * area.h / total).max(1);
            let at = ((area.h - k) as f64 * (scroll as f64 / (total - area.h) as f64).clamp(0.0, 1.0)).round() as i32;
            for y in 0..area.h { let hit = y >= at && y < at + k; self.cv.text(self.cv.w - 1, area.y + y, if hit { "┃" } else { "│" }, fg(if hit { DIM } else { CHIP })); }
            self.hots.push((Rect::new(self.cv.w - 1, area.y, 1, area.h), Act::Scroll(area.y, area.h)));
        }
        self.cv.unclip();
    }
    fn picture(&mut self, v: &Video, r: Rect) { self.shot(&v.id, r); }
    fn shot(&mut self, id: &str, r: Rect) {
        match self.thumb(id) {
            Some(Shot::Id(n)) => self.cv.image(n, r, THUMB),
            Some(Shot::Raw(p)) => self.cv.paint(r, &p, self.store.mode == Mode::Ascii),
            None => self.cv.fill(r, Some((30, 30, 36))),
        }
    }
    fn bar(&mut self, x: i32, y: i32, w: i32, k: f64, hot: bool) {
        let n = (k.clamp(0.0, 1.0) * w as f64).round() as i32;
        for i in 0..w { self.cv.text(x + i, y, if hot { "━" } else if i < n { "━" } else { "─" }, fg(if i < n { RED } else { EDGE })); }
        if hot && w > 0 { self.cv.text(x + n.min(w - 1), y, "●", fg(RED)); }
    }

    // ---- плеер

    /// Полоса перемотки во всю ширину.
    fn seekbar(&mut self, x: i32, y: i32, w: i32) {
        let d = self.length();
        let on = self.hot(Rect::new(x, y, w, 1), Act::Seek(x, w)) || matches!(self.drag, Some(Act::Seek(..)));
        self.bar(x, y, w, d.map_or(0.0, |d| self.position() / d), on);
        // Куски, которые будут пропущены
        if let Some(d) = d.filter(|_| self.skips_for == self.playing.id) {
            for s in &self.skips {
                if !self.store.skip.contains(&s.kind) { continue; }
                let c = |t: f64| (t / d * w as f64) as i32;
                for i in c(s.from)..=c(s.to).min(w - 1) { self.cv.text(x + i, y, "━", fg(GREEN)); }
            }
        }
        if let (true, Some(d)) = (on, d) {
            let s = format!(" {} ", clock(d * ((self.mouse.0 - x) as f64 / (w - 1).max(1) as f64).clamp(0.0, 1.0)));
            let n = s.len() as i32;
            self.cv.text((self.mouse.0 + 2).clamp(x, (x + w - n).max(x)), y, &s, Style { fg: Some(BLACK), bg: Some(WHITE), bold: true });
        }
    }
    fn controls(&mut self, x: i32, y: i32, right: i32) -> i32 {
        let wait = self.player.as_ref().map_or(!self.ended, |p| p.waiting);
        let mut x = self.button(x, y, "|◀", Act::Prev, false);
        let play = if wait { format!("{} ", spinner()) } else if self.ended { "↻ ".into() } else if self.player.as_ref().is_some_and(|p| p.paused) { "▶ ".into() } else { "▮▮".into() };
        x = self.button(x, y, &play, Act::Pause, false);
        x = self.button(x, y, "▶|", Act::Next, false);
        let t = format!("{} / {}", clock(self.position()), self.length().map_or("эфир".into(), clock));
        x = self.cv.text(x + 1, y, &t, Style::default()) + 2;
        if x + 24 < right {
            let on = self.hot(Rect::new(x, y, 5, 1), Act::Mute);
            self.cv.text(x, y, "звук", fg(if self.muted { EDGE } else if on { WHITE } else { DIM }));
            let on = self.hot(Rect::new(x + 5, y, 10, 1), Act::Volume(x + 5, 10));
            self.bar(x + 5, y, 10, if self.muted { 0.0 } else { self.store.volume as f64 }, on);
            x = self.cv.text(x + 16, y, &if self.muted { "выкл".into() } else { format!("{:.0}%", self.store.volume * 100.0) }, fg(DIM)) + 2;
        }
        x
    }
    fn screen(&mut self, r: Rect) {
        self.hots.push((r, Act::Pause));
        let Some(p) = &self.player else {
            let s = if !self.error.is_empty() { self.error.clone() } else if self.ended { "Конец".into() } else { format!("{} Открываю", spinner()) };
            self.cv.line((r.x + (r.w - s.chars().count() as i32) / 2).max(r.x), r.y + r.h / 2, r.w, &s, fg(DIM));
            return;
        };
        let (pw, ph) = if self.audio { (16, 9) } else { p.size };
        let shown = p.shown > 0;
        let a = pw as f64 / ph as f64 / self.cell;
        let (c, l) = if r.h as f64 * a <= r.w as f64 { (r.h as f64 * a, r.h as f64) } else { (r.w as f64, r.w as f64 / a) };
        let (c, l) = ((c.round() as i32).clamp(1, r.w), (l.round() as i32).clamp(1, r.h));
        let at = Rect::new(r.x + (r.w - c) / 2, r.y + (r.h - l) / 2, c, l);
        if self.audio {
            // Отдельный ключ: то же превью может быть и в списке, а картинка в терминале стоит в одном месте
            let id = format!("♪{}", self.playing.id);
            self.shot(&id, at);
        } else if let Some(f) = self.frame.clone() { self.cv.paint(at, &f, self.store.mode == Mode::Ascii); }
        else if shown && self.store.mode == Mode::Kitty { self.cv.image(VIDEO, at, (pw as u32, ph as u32)); }
    }
    /// Две строки под видео: поверх картинки текст не положить.
    fn captions_at(&mut self, x: i32, y: i32, w: i32) {
        let lines = wrap(&self.say.join(" "), (w - 4).max(10) as usize, 2);
        for (i, s) in lines.iter().enumerate() {
            let n = width(s).min(w);
            self.cv.line(x + (w - n) / 2, y + i as i32, n, s, Style { fg: Some(WHITE), bg: None, bold: true });
        }
    }
    /// Звук, субтитры, скорость, сохранить.
    fn extras(&mut self, x: i32, y: i32, long: bool) -> i32 {
        let pick = |a: &str, b: &str| if long { a.to_string() } else { b.to_string() };
        let x = self.button(x, y, &pick("🎧 Только звук", "🎧"), Act::Audio, self.audio);
        let x = self.button(x, y, &pick("Субтитры", "CC"), Act::Open(Menu::Captions), self.cap.is_some());
        let s = format!("{}x", self.speed);
        let x = self.button(x, y, &if long { format!("Скорость {s}") } else { s }, Act::Open(Menu::Speed), self.speed != 1.0);
        let v = self.playing.clone();
        self.button(x, y, &pick("+ Сохранить", "+"), Act::Open(Menu::Save(v)), false)
    }
    fn watch(&mut self) {
        let (w, h) = (self.cv.w, self.cv.h);
        if self.full {
            let c = if self.cap.is_some() { 2 } else { 0 };
            self.screen(Rect::new(0, 0, w, h - 2 - c));
            if c > 0 { self.captions_at(0, h - 4, w); }
            self.seekbar(1, h - 2, w - 2);
            let b = w - 19;
            let x = self.controls(1, h - 1, b);
            if self.note.is_some() { if x + 45 < b { self.notice(x + 1, h - 1); } } else if x + 24 < b { self.extras(x + 1, h - 1, false); }
            self.button(b, h - 1, "Свернуть экран", Act::Full, false);
            return;
        }
        self.header();
        let side = if w >= 100 { (w * 3 / 10).clamp(34, 48) } else { 0 };
        let vw = w - side - 3;
        let c = if self.cap.is_some() { 2 } else { 0 };
        let vh = ((vw as f64 * self.cell * 9.0 / 16.0).round() as i32).min(h - 9 - c);
        self.screen(Rect::new(1, 3, vw, vh));
        if c > 0 { self.captions_at(1, 3 + vh, vw); }
        let y = 3 + vh + c;
        self.seekbar(1, y, vw);
        let b = vw - 27;
        self.controls(1, y + 1, b);
        let x = self.button(b, y + 1, "На весь экран", Act::Full, false);
        self.button(x, y + 1, "В угол", Act::Dock, false);
        let wide = vw >= 60;
        if self.note.is_none() { self.extras(1, y + 2, wide); }
        else if vw >= 110 { let x = self.extras(1, y + 2, wide); self.notice(x + 1, y + 2); }
        else { self.notice(2, y + 2); }
        let v = self.playing.clone();
        self.cv.line(2, y + 3, vw - 2, &v.title, bold());
        // Качество справа, канал слева
        let q = 6 * QUALITY.len() as i32 + 3;
        let mut x = vw - q;
        for s in QUALITY { x = self.button(x, y + 4, &s.to_string(), Act::Quality(s), s == self.store.quality); }
        let all = vw - q - 4;
        let sub = (all >= 34 && !v.channel_url.is_empty()).then(|| if self.store.follows(&v.channel_url) { "Отписаться" } else { "Подписаться" });
        let room = all - sub.map_or(0, |s| width(s) + 3);
        let name = crate::term::fit(&v.channel, (room as usize).min(v.channel.chars().count() + 2)).trim_end().to_string();
        if !name.is_empty() {
            let mut x = self.button(2, y + 4, &name, Act::Channel, false);
            if let Some(s) = sub { x = self.button(x, y + 4, s, Act::Follow(Chan { name: v.channel.clone(), url: v.channel_url.clone(), acc: false }), false); }
            let mut i = vec![];
            if let Some(n) = v.views { i.push(views(n)); }
            if !self.date.is_empty() { i.push(self.date.clone()); }
            self.cv.line(x + 1, y + 4, all - x, &i.join(" · "), fg(DIM));
        }
        let r = if side > 0 { Rect::new(w - side - 1, 3, side, h - 3) } else { Rect::new(1, y + 6, w - 2, h - y - 6) };
        self.upnext(r);
        self.dropdown();
    }
    fn upnext(&mut self, r: Rect) {
        if r.h < 4 { return; }
        self.cv.frame(r, fg(EDGE));
        self.cv.text(r.x + 2, r.y, " Далее ", bold());
        let s = if self.store.auto { "автоплей вкл" } else { "автоплей выкл" };
        self.button(r.x + r.w - s.chars().count() as i32 - 4, r.y, s, Act::Auto, self.store.auto);
        let a = Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2);
        self.next_area = r;
        let most = (self.next.len() as i32 * 5 - a.h).max(0);
        self.next_scroll = self.next_scroll.clamp(0, most);
        self.cv.clip(a);
        for i in 0..self.next.len() {
            let y = a.y + i as i32 * 5 - self.next_scroll;
            if y + 5 <= a.y || y >= a.y + a.h { continue; }
            let v = self.next[i].clone();
            let l = Rect::new(a.x, y, a.w, 5);
            if self.hot(l.clip(a), Act::PlayNext(i)) { self.cv.fill(Rect::new(a.x, y, a.w, 4), Some(HOVER)); }
            self.picture(&v, Rect::new(a.x, y, 14, 4));
            let (x, w) = (a.x + 15, a.w - 16);
            for (k, s) in wrap(&v.title, w as usize, 2).iter().enumerate() { self.cv.line(x, y + k as i32, w, s, Style::default()); }
            self.cv.line(x, y + 2, w, &v.channel, fg(DIM));
            self.cv.line(x, y + 3, w, &about(&v), fg(DIM));
        }
        if self.next.is_empty() { self.cv.line(a.x + 1, a.y + 1, a.w - 2, &if self.next_ready { "Ничего похожего".into() } else { format!("{} Подбираю похожее", spinner()) }, fg(DIM)); }
        self.cv.unclip();
    }
    /// Мини-плеер внизу, пока листаешь.
    fn dock(&mut self, r: Rect) {
        self.cv.frame(r, fg(EDGE));
        self.screen(Rect::new(r.x + 1, r.y + 1, 18, 5));
        self.hots.push((Rect::new(r.x + 1, r.y + 1, 18, 5), Act::Undock));
        let (x, w) = (r.x + 21, r.w - 23);
        let v = self.playing.clone();
        let on = self.hot(Rect::new(x, r.y + 1, w, 1), Act::Undock);
        self.cv.line(x, r.y + 1, w, &v.title, Style { bold: true, fg: on.then_some(RED), bg: None });
        self.cv.line(x, r.y + 2, w, &v.channel, fg(DIM));
        self.seekbar(x, r.y + 3, w);
        self.notice(x, r.y + 4);
        let b = r.x + r.w - 27;
        let e = self.controls(x, r.y + 5, b);
        if e + 6 < b { self.button(e, r.y + 5, "🎧", Act::Audio, self.audio); }
        let n = self.button(b, r.y + 5, "Развернуть", Act::Undock, false);
        self.button(n, r.y + 5, "✕ Закрыть", Act::Close, false);
    }
}
pub fn if_video(p: Option<&Player>) -> impl Fn(u32) -> (u32, u32) {
    let s = p.map_or((16, 9), |p| (p.size.0 as u32, p.size.1 as u32));
    move |id| if id == VIDEO { s } else { THUMB }
}
