//! Вывод в терминал: байты как есть и картинки по протоколу Kitty с прямой передачей (t=d).
use std::io::Write;

/// Чем отправлять картинки. В протоколе f=100 это PNG, но Iskra понимает там и JPEG: кадр легче в десятки раз.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Codec { Jpeg, Rgb, Raw }

pub struct Out {
    pub buf: Vec<u8>,
    file: std::mem::ManuallyDrop<std::fs::File>,
    #[cfg(windows)]
    old: (u32, u32),
    pub sent: u64,
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetStdHandle(n: u32) -> *mut c_void;
        pub fn GetConsoleMode(h: *mut c_void, m: *mut u32) -> i32;
        pub fn SetConsoleMode(h: *mut c_void, m: u32) -> i32;
        pub fn GetConsoleOutputCP() -> u32;
        pub fn SetConsoleOutputCP(cp: u32) -> i32;
    }
    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn timeBeginPeriod(ms: u32) -> u32;
    }
}

impl Out {
    #[cfg(windows)]
    pub fn new() -> Out {
        use std::os::windows::io::FromRawHandle;
        // Мимо std::io::stdout: она переводит всё в UTF-16 мелкими кусками, для видео это слишком медленно.
        unsafe {
            let h = win::GetStdHandle(-11i32 as u32);
            let mut mode = 0;
            win::GetConsoleMode(h, &mut mode);
            let old = (mode, win::GetConsoleOutputCP());
            win::SetConsoleMode(h, mode | 1 | 4 | 8);
            win::SetConsoleOutputCP(65001);
            win::timeBeginPeriod(1); // иначе ожидание округляется до 15 мс и кадры дёргаются
            Out { buf: vec![], file: std::mem::ManuallyDrop::new(std::fs::File::from_raw_handle(h)), old, sent: 0 }
        }
    }
    #[cfg(unix)]
    pub fn new() -> Out {
        use std::os::fd::FromRawFd;
        Out { buf: vec![], file: std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) }), sent: 0 }
    }
    pub fn restore(&self) {
        #[cfg(windows)]
        unsafe {
            win::SetConsoleMode(win::GetStdHandle(-11i32 as u32), self.old.0);
            win::SetConsoleOutputCP(self.old.1);
        }
    }
    pub fn flush(&mut self) {
        self.sent += self.buf.len() as u64;
        let _ = self.file.write_all(&self.buf);
        self.buf.clear();
    }
    pub fn put(&mut self, s: &str) { self.buf.extend_from_slice(s.as_bytes()); }
    pub fn at(&mut self, x: u16, y: u16) { self.put(&format!("\x1b[{};{}H", y + 1, x + 1)); }

    /// Команда Kitty с данными: base64 кусками по 4096, как требует протокол.
    fn kitty(&mut self, keys: &str, data: &[u8]) {
        let b = base64(data);
        let n = b.len().div_ceil(4096).max(1);
        for i in 0..n {
            let more = (i + 1 < n) as u8;
            if i == 0 { self.put(&format!("\x1b_G{keys},t=d,q=2,m={more};")); } else { self.put(&format!("\x1b_Gq=2,m={more};")); }
            self.buf.extend_from_slice(&b[i * 4096..((i + 1) * 4096).min(b.len())]);
            self.put("\x1b\\");
        }
    }
    /// Загрузить картинку, не показывая.
    pub fn image(&mut self, id: u32, pic: &Pic) { self.send(id, pic, "a=t"); }
    fn send(&mut self, id: u32, pic: &Pic, act: &str) {
        match pic {
            Pic::Jpeg(d) => self.kitty(&format!("{act},i={id},f=100"), d),
            Pic::Raw(_) => {}
            Pic::Rgb { w, h, z } => self.kitty(&format!("{act},i={id},f=24,s={w},v={h},o=z"), z),
        }
    }
    /// Новый кадр на то же место и с той же обрезкой.
    pub fn frame(&mut self, id: u32, pic: &Pic, c: i32, r: i32, src: Option<(u32, u32, u32, u32)>) {
        let cut = src.map_or(String::new(), |(x, y, w, h)| format!(",x={x},y={y},w={w},h={h}"));
        self.send(id, pic, &format!("a=T,p=1,C=1,c={c},r={r}{cut}"));
    }
    /// Убрать с экрана, загруженное оставить.
    pub fn hide_images(&mut self) { self.put("\x1b_Ga=d,d=a,q=2\x1b\\"); }
    pub fn drop_image(&mut self, id: u32) { self.put(&format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\")); }
}

/// Пиксели RGB, из которых картинку собирают символами.
pub struct Raw { pub w: usize, pub h: usize, pub d: Vec<u8> }
#[derive(Clone)]
pub enum Pic { Jpeg(Vec<u8>), Rgb { w: usize, h: usize, z: Vec<u8> }, Raw(std::sync::Arc<Raw>) }
impl Pic {
    pub fn rgb(w: usize, h: usize, d: &[u8]) -> Pic {
        let mut e = flate2::write::ZlibEncoder::new(Vec::with_capacity(d.len() / 2), flate2::Compression::fast());
        let _ = e.write_all(d);
        Pic::Rgb { w, h, z: e.finish().unwrap_or_default() }
    }
    pub fn from_jpeg(d: Vec<u8>, codec: Codec) -> Option<Pic> {
        if codec == Codec::Jpeg { return Some(Pic::Jpeg(d)); }
        let mut j = zune_jpeg::JpegDecoder::new(&d);
        let p = j.decode().ok()?;
        let (w, h) = j.dimensions()?;
        if p.len() != w * h * 3 { return None; }
        if codec == Codec::Rgb { return Some(Pic::rgb(w, h, &p)); }
        // Для символов хватает четверти, зато в памяти превью почти ничего не весят
        let (k, mut d) = (4, vec![]);
        for y in 0..h / k { for x in 0..w / k { for c in 0..3 {
            let s: u32 = (0..k * k).map(|i| p[((y * k + i / k) * w + x * k + i % k) * 3 + c] as u32).sum();
            d.push((s / (k * k) as u32) as u8);
        } } }
        Some(Pic::Raw(std::sync::Arc::new(Raw { w: w / k, h: h / k, d })))
    }
}

pub fn base64(d: &[u8]) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        let g = |s: u32| T[(n >> s & 63) as usize];
        out.extend([g(18), g(12), if c.len() > 1 { g(6) } else { b'=' }, if c.len() > 2 { g(0) } else { b'=' }]);
    }
    out
}

/// Чужой текст (названия) не должен управлять терминалом. Возвращает ровно w клеток.
pub fn fit(s: &str, w: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    let clean: Vec<(char, usize)> = s.chars().filter(|c| !c.is_control()).map(|c| (c, c.width().unwrap_or(0))).filter(|c| c.1 > 0).collect();
    let total: usize = clean.iter().map(|c| c.1).sum();
    let (mut out, mut n) = (String::new(), 0);
    let max = if total > w { w.saturating_sub(1) } else { w };
    for (c, k) in clean {
        if n + k > max { break; }
        out.push(c);
        n += k;
    }
    if total > w && w > 0 { out.push('…'); n += 1; }
    out.extend(std::iter::repeat_n(' ', w.saturating_sub(n)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn b64() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] { assert_eq!(base64(a.as_bytes()), b.as_bytes()); }
    }
    #[test] fn fits() {
        assert_eq!(fit("привет", 4), "при…");
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(fit("世界世界", 5), "世界…");
        assert_eq!(fit("世界世", 4), "世… ");
        assert_eq!(fit("a\x1b[31mb\n", 8), "a[31mb  ");
        assert_eq!(fit("abc", 0), "");
    }
}
