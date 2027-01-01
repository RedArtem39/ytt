//! Холст: клетки и картинки. В терминал уходит только то, что изменилось с прошлого раза.
use crate::term::{Out, fit};
use unicode_width::UnicodeWidthChar;

pub type Rgb = (u8, u8, u8);
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Style { pub fg: Option<Rgb>, pub bg: Option<Rgb>, pub bold: bool }
#[derive(Clone, Copy, PartialEq)]
struct Cell { c: char, s: Style } // c = '\0' у второй половины широкого символа

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect { Rect { x, y, w, h } }
    pub fn has(&self, p: (i32, i32)) -> bool { p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h }
    pub fn clip(&self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.x + self.w).min(o.x + o.w) - x, (self.y + self.h).min(o.y + o.h) - y)
    }
}
#[derive(Clone, Copy, PartialEq)]
pub struct Image { pub id: u32, pub r: Rect, pub src: Option<(u32, u32, u32, u32)> }

pub struct Canvas { pub w: i32, pub h: i32, now: Vec<Cell>, old: Vec<Cell>, images: Vec<Image>, shown: Vec<Image>, clip: Rect, pub cursor: Option<(i32, i32)> }
const BLANK: Cell = Cell { c: ' ', s: Style { fg: None, bg: None, bold: false } };

impl Canvas {
    pub fn new() -> Canvas { Canvas { w: 0, h: 0, now: vec![], old: vec![], images: vec![], shown: vec![], clip: Rect::new(0, 0, 0, 0), cursor: None } }
    pub fn begin(&mut self, w: i32, h: i32, out: &mut Out) {
        if (w, h) != (self.w, self.h) {
            (self.w, self.h) = (w, h);
            self.old = vec![BLANK; (w * h) as usize];
            self.shown.clear();
            out.hide_images();
            out.put("\x1b[0m\x1b[2J");
        }
        self.now.clear();
        self.now.resize((w * h) as usize, BLANK);
        self.images.clear();
        self.cursor = None;
        self.unclip();
    }
    pub fn clip(&mut self, r: Rect) { self.clip = r.clip(Rect::new(0, 0, self.w, self.h)); }
    pub fn unclip(&mut self) { self.clip = Rect::new(0, 0, self.w, self.h); }
    pub fn text(&mut self, x: i32, y: i32, s: &str, st: Style) -> i32 {
        let mut x = x;
        for c in s.chars() {
            let n = c.width().unwrap_or(0) as i32;
            if n == 0 { continue; }
            if self.clip.has((x, y)) && self.clip.has((x + n - 1, y)) {
                let i = (y * self.w + x) as usize;
                // Без своего фона текст ложится на тот, что уже есть
                let bg = st.bg.or(self.now[i].s.bg);
                let s = Style { bg, ..st };
                self.now[i] = Cell { c, s };
                if n == 2 { self.now[i + 1] = Cell { c: '\0', s }; }
            }
            x += n;
        }
        x
    }
    /// Текст ровно в w клеток: длинный обрежется многоточием.
    pub fn line(&mut self, x: i32, y: i32, w: i32, s: &str, st: Style) { if w > 0 { self.text(x, y, &fit(s, w as usize), st); } }
    pub fn fill(&mut self, r: Rect, bg: Option<Rgb>) {
        let r = r.clip(self.clip);
        for y in r.y..r.y + r.h { for x in r.x..r.x + r.w { self.now[(y * self.w + x) as usize] = Cell { c: ' ', s: Style { bg, ..Default::default() } }; } }
    }
    pub fn frame(&mut self, r: Rect, st: Style) {
        if r.w < 2 || r.h < 2 { return; }
        let mid = "─".repeat(r.w as usize - 2);
        self.text(r.x, r.y, &format!("╭{mid}╮"), st);
        self.text(r.x, r.y + r.h - 1, &format!("╰{mid}╯"), st);
        for y in r.y + 1..r.y + r.h - 1 { self.text(r.x, y, "│", st); self.text(r.x + r.w - 1, y, "│", st); }
    }
    /// size: размер картинки в пикселях, нужен, чтобы показать только видимую часть.
    pub fn image(&mut self, id: u32, r: Rect, size: (u32, u32)) {
        let v = r.clip(self.clip);
        if v.w <= 0 || v.h <= 0 { return; }
        let src = (v != r).then(|| {
            let px = |a: i32, n: i32, s: u32| (a as f32 / n as f32 * s as f32).round() as u32;
            (px(v.x - r.x, r.w, size.0), px(v.y - r.y, r.h, size.1), px(v.w, r.w, size.0).max(1), px(v.h, r.h, size.1).max(1))
        });
        self.images.push(Image { id, r: v, src });
    }
    /// Картинка символами: цветные знаки по яркости или половинки клеток.
    pub fn paint(&mut self, r: Rect, p: &crate::term::Raw, ascii: bool) {
        if p.w == 0 || p.h == 0 { return; }
        let v = r.clip(self.clip);
        // Средний цвет куска, где x и y идут по сетке n на m
        let mean = |x: i32, n: i32, y: i32, m: i32| -> Rgb {
            let (x0, y0) = ((x as usize * p.w) / n as usize, (y as usize * p.h) / m as usize);
            let (x1, y1) = ((((x + 1) as usize * p.w) / n as usize).clamp(x0 + 1, p.w.max(x0 + 1)), (((y + 1) as usize * p.h) / m as usize).clamp(y0 + 1, p.h.max(y0 + 1)));
            let (mut s, mut k) = ([0u32; 3], 0);
            for j in y0..y1.min(p.h) { for i in x0..x1.min(p.w) { let o = (j * p.w + i) * 3; for c in 0..3 { s[c] += p.d[o + c] as u32; } k += 1; } }
            let k = k.max(1);
            ((s[0] / k) as u8, (s[1] / k) as u8, (s[2] / k) as u8)
        };
        // Чуть грубее цвет: соседние клетки чаще совпадают, в терминал уходит меньше
        let q = |c: Rgb| (c.0 & 0xf8, c.1 & 0xf8, c.2 & 0xf8);
        for y in v.y..v.y + v.h { for x in v.x..v.x + v.w {
            let (cx, cy) = (x - r.x, y - r.y);
            let cell = if ascii {
                const RAMP: &[u8] = b" .,:;i1tfLCG08@";
                let c = mean(cx, r.w, cy, r.h);
                let l = (c.0 as u32 * 54 + c.1 as u32 * 183 + c.2 as u32 * 19) / 256;
                let top = c.0.max(c.1).max(c.2).max(1) as u32;
                // Яркость передаёт сам знак, поэтому цвет берём ярче
                let up = |v: u8| (v as u32 * (top + 2 * 255) / 3 / top).min(255) as u8;
                Cell { c: RAMP[(l as usize * RAMP.len() / 256).min(RAMP.len() - 1)] as char, s: Style { fg: Some(q((up(c.0), up(c.1), up(c.2)))), bg: Some((8, 8, 10)), bold: false } }
            } else {
                Cell { c: '▀', s: Style { fg: Some(q(mean(cx, r.w, cy * 2, r.h * 2))), bg: Some(q(mean(cx, r.w, cy * 2 + 1, r.h * 2))), bold: false } }
            };
            self.now[(y * self.w + x) as usize] = cell;
        } }
    }
    /// Картинки рисуются поверх фона клеток, поэтому из-под меню их надо подвинуть.
    pub fn cover(&mut self, m: Rect, size: impl Fn(u32) -> (u32, u32)) {
        for i in &mut self.images {
            let (r, o) = (i.r, i.r.clip(m));
            if o.w <= 0 || o.h <= 0 { continue; }
            // Оставляем самый большой кусок: сверху, снизу, слева или справа от меню
            let best = [Rect::new(r.x, r.y, r.w, o.y - r.y), Rect::new(r.x, o.y + o.h, r.w, r.y + r.h - o.y - o.h), Rect::new(r.x, r.y, o.x - r.x, r.h), Rect::new(o.x + o.w, r.y, r.x + r.w - o.x - o.w, r.h)]
                .into_iter().max_by_key(|b| b.w.max(0) * b.h.max(0)).unwrap();
            let (sx, sy, sw, sh) = i.src.unwrap_or((0, 0, size(i.id).0, size(i.id).1));
            let px = |a: i32, n: i32, s: u32| (a.max(0) as f32 / n as f32 * s as f32) as u32;
            i.src = Some((sx + px(best.x - r.x, r.w, sw), sy + px(best.y - r.y, r.h, sh), px(best.w, r.w, sw).max(1), px(best.h, r.h, sh).max(1)));
            i.r = best;
        }
        self.images.retain(|i| i.r.w > 0 && i.r.h > 0);
    }
    pub fn placed(&self, id: u32) -> Option<Image> { self.shown.iter().find(|i| i.id == id).copied() }
    pub fn forget(&mut self, id: u32) { self.shown.retain(|i| i.id != id); }
    pub fn finish(&mut self, out: &mut Out) {
        out.put("\x1b[?2026h\x1b[?25l");
        for i in &self.shown { if !self.images.iter().any(|n| n.id == i.id) { out.put(&format!("\x1b_Ga=d,d=i,i={},p=1,q=2\x1b\\", i.id)); } }
        let (mut at, mut st) = ((-1, -1), None);
        for y in 0..self.h {
            for x in 0..self.w {
                let i = (y * self.w + x) as usize;
                let n = self.now[i];
                if n == self.old[i] || n.c == '\0' { continue; }
                if at != (x, y) { out.at(x as u16, y as u16); }
                if st != Some(n.s) {
                    // Сбрасываем, только когда что-то гаснет: видео символами меняет цвет в каждой клетке
                    let was = st.filter(|o: &Style| o.bold == n.s.bold && (o.fg.is_none() || n.s.fg.is_some()) && (o.bg.is_none() || n.s.bg.is_some()));
                    let mut p = vec![];
                    if was.is_none() { p.push(if n.s.bold { "0;1".into() } else { "0".to_string() }); }
                    if let Some((r, g, b)) = n.s.fg.filter(|_| was.is_none_or(|o| o.fg != n.s.fg)) { p.push(format!("38;2;{r};{g};{b}")); }
                    if let Some((r, g, b)) = n.s.bg.filter(|_| was.is_none_or(|o| o.bg != n.s.bg)) { p.push(format!("48;2;{r};{g};{b}")); }
                    out.put(&format!("\x1b[{}m", p.join(";")));
                    st = Some(n.s);
                }
                out.put(n.c.encode_utf8(&mut [0; 4]));
                let w = n.c.width().unwrap_or(1) as i32;
                // Ширину необычных символов терминалы считают по-разному, после них ставим курсор заново
                at = if n.c.is_alphanumeric() || n.c.is_ascii() || ('\u{2500}'..'\u{2600}').contains(&n.c) { (x + w, y) } else { (-1, -1) };
            }
        }
        out.put("\x1b[0m");
        for i in &self.images {
            if self.shown.contains(i) { continue; }
            out.at(i.r.x as u16, i.r.y as u16);
            let src = i.src.map_or(String::new(), |(x, y, w, h)| format!(",x={x},y={y},w={w},h={h}"));
            out.put(&format!("\x1b_Ga=p,i={},p=1,C=1,c={},r={}{src},q=2\x1b\\", i.id, i.r.w, i.r.h));
        }
        if let Some((x, y)) = self.cursor { out.at(x as u16, y as u16); out.put("\x1b[?25h"); }
        out.put("\x1b[?2026l");
        std::mem::swap(&mut self.now, &mut self.old);
        std::mem::swap(&mut self.images, &mut self.shown);
    }
}

/// Перенос по словам, не больше max строк.
pub fn wrap(s: &str, w: usize, max: usize) -> Vec<String> {
    let width = |s: &str| s.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
    let mut out = vec![String::new()];
    for word in s.split_whitespace() {
        let last = out.last_mut().unwrap();
        if last.is_empty() { *last = word.into(); }
        else if width(last) + 1 + width(word) <= w || out.len() == max { let l = out.last_mut().unwrap(); l.push(' '); l.push_str(word); }
        else { out.push(word.into()); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn wraps() {
        assert_eq!(wrap("раз два три четыре", 7, 2), ["раз два", "три четыре"]);
        assert_eq!(wrap("", 7, 2), [""]);
    }
    #[test] fn crops_and_covers() {
        let mut c = Canvas { w: 20, h: 20, now: vec![BLANK; 400], old: vec![BLANK; 400], images: vec![], shown: vec![], clip: Rect::new(0, 5, 20, 10), cursor: None };
        c.image(1, Rect::new(0, 0, 10, 10), (100, 100));
        assert_eq!((c.images[0].r, c.images[0].src), (Rect::new(0, 5, 10, 5), Some((0, 50, 100, 50))));
        c.image(2, Rect::new(0, 6, 10, 4), (100, 100));
        c.cover(Rect::new(0, 0, 9, 7), |_| (100, 100));
        assert_eq!((c.images[1].r, c.images[1].src), (Rect::new(0, 7, 10, 3), Some((0, 25, 100, 75))));
        c.cover(Rect::new(0, 0, 10, 20), |_| (100, 100));
        assert!(c.images.is_empty());
    }
}
