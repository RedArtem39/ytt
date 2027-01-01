//! YouTube через yt-dlp: списки роликов и адреса потоков.
use serde_json::Value;
use std::process::{Command, Stdio};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Video { pub id: String, pub url: String, pub title: String, pub channel: String, pub channel_url: String, pub secs: Option<f64>, pub views: Option<u64>, pub at: f64, pub date: f64 }
pub struct Streams { pub info: Video, pub date: String, pub video: String, pub audio: Option<String>, pub w: f64, pub h: f64, pub fps: f64, pub secs: Option<f64>, pub caps: Vec<Cap> }
/// Дорожка субтитров.
#[derive(Clone, PartialEq, Debug)]
pub struct Cap { pub lang: String, pub name: String, pub url: String }

/// Откуда взялась страница со списком.
#[derive(Clone, PartialEq, Debug)]
pub enum Source { Home(Option<(String, String)>), History, Search(String), Channel { name: String, url: String }, Subs, List(String), Feed { name: String, url: String } }
pub const PAGE: usize = 30;

/// Папка с настройками и библиотекой.
pub fn dir() -> std::path::PathBuf {
    let d = std::env::var_os("YTT_DIR").map(std::path::PathBuf::from).or_else(|| std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("ytt")))
        .or_else(|| std::env::var_os("HOME").map(|d| std::path::PathBuf::from(d).join(".local/share/ytt"))).unwrap_or_default();
    let _ = std::fs::create_dir_all(&d);
    d
}
fn run(args: &[&str]) -> Result<Vec<u8>, String> {
    let mut c = Command::new("yt-dlp");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    let o = c.args(["--no-warnings", "--encoding", "utf-8"]).args(args).stdin(Stdio::null()).output()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "не найден yt-dlp, поставь: winget install yt-dlp".to_string() } else { e.to_string() })?;
    if o.status.success() && !o.stdout.is_empty() { return Ok(o.stdout); }
    let e = String::from_utf8_lossy(&o.stderr);
    Err(e.lines().rfind(|l| l.contains("ERROR")).or(e.lines().last()).unwrap_or("yt-dlp ничего не вернул").trim_start_matches("ERROR: ").to_string())
}
pub fn is_url(s: &str) -> bool { s.starts_with("https://") || s.starts_with("http://") }
/// Ролик по ссылке: номер нужен сразу, чтобы вспомнить место остановки.
pub fn by_url(u: &str) -> Video {
    let rest = ["watch?v=", "youtu.be/", "/shorts/", "/live/", "/embed/", "&v="].iter().find_map(|k| u.split_once(k)).map_or("", |p| p.1);
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
    let ok = id.len() == 11 && u.contains("youtu");
    Video { title: u.into(), url: if ok { format!("https://www.youtube.com/watch?v={id}") } else { u.into() }, id: if ok { id } else { String::new() }, ..Default::default() }
}
fn entries(url: &str, from: usize, n: usize, cookies: &[String]) -> Result<Vec<Value>, String> {
    let range = format!("{}:{}", from + 1, from + n);
    let mut a = vec!["--flat-playlist", "-J", "-I", &range, "--extractor-args", "youtubetab:approximate_date"];
    a.extend(cookies.iter().map(|s| s.as_str()));
    a.extend(["--", url]);
    let mut j: Value = serde_json::from_slice(&run(&a)?).map_err(|e| e.to_string())?;
    Ok(j["entries"].as_array_mut().map(std::mem::take).unwrap_or_default())
}
fn flat(url: &str, from: usize) -> Result<Vec<Video>, String> { Ok(entries(url, from, PAGE, &[])?.iter().filter_map(video).collect()) }

// ---- аккаунт: куки браузера, только чтение списков

/// Откуда можно взять куки: (название, значение для настроек).
pub fn browsers() -> Vec<(String, String)> {
    let mut out = vec![];
    let roots: Vec<(&str, std::path::PathBuf)> = if cfg!(windows) {
        let a = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
        vec![("Firefox", a.join("Mozilla/Firefox/Profiles")), ("Zen", a.join("zen/Profiles")), ("LibreWolf", a.join("librewolf/Profiles")), ("Waterfox", a.join("Waterfox/Profiles")), ("Floorp", a.join("Floorp/Profiles"))]
    } else {
        let h = std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        vec![("Firefox", h.join(".mozilla/firefox")), ("Zen", h.join(".zen")), ("LibreWolf", h.join(".librewolf"))]
    };
    for (name, root) in roots {
        // Профилей бывает несколько, нужен тот, которым пользуются
        let best = std::fs::read_dir(root).into_iter().flatten().flatten().filter_map(|d| Some((std::fs::metadata(d.path().join("cookies.sqlite")).ok()?.modified().ok()?, d.path()))).max();
        if let Some((_, p)) = best { out.push((name.into(), format!("firefox:{}", p.display()))); }
    }
    // В Windows Chrome и его родня шифруют куки так, что снаружи не прочитать
    #[cfg(unix)]
    for (name, key, path) in [("Chrome", "chrome", ".config/google-chrome"), ("Chromium", "chromium", ".config/chromium"), ("Brave", "brave", ".config/BraveSoftware/Brave-Browser")] {
        if std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(path).exists() { out.push((name.into(), key.into())); }
    }
    if dir().join("cookies.txt").exists() { out.push(("cookies.txt".into(), "file".into())); }
    out
}
fn cookies(account: &str) -> Vec<String> {
    match account { "" => vec![], "file" => vec!["--cookies".into(), dir().join("cookies.txt").display().to_string()], b => vec!["--cookies-from-browser".into(), b.into()] }
}
/// Ответ без входа YouTube объясняет непонятно, говорим по-русски.
fn login(e: String) -> String {
    if ["Login details", "401", "does not exist", "Failed to resolve"].iter().any(|k| e.contains(k)) { "YouTube не узнал аккаунт: открой youtube.com в этом браузере и войди".into() } else { e }
}
pub fn feed(url: &str, account: &str, from: usize) -> Result<Vec<Video>, String> {
    let v: Vec<Video> = entries(url, from, PAGE, &cookies(account)).map_err(login)?.iter().filter_map(video).collect();
    if v.is_empty() && from == 0 { return Err("Пусто. Если так быть не должно, проверь, что в браузере выполнен вход в YouTube".into()); }
    Ok(v)
}
/// Плейлисты аккаунта или его подписки: (название, ссылка).
pub fn account(what: &str, account: &str) -> Result<Vec<(String, String)>, String> {
    let v = entries(&format!("https://www.youtube.com/feed/{what}"), 0, 1000, &cookies(account)).map_err(login)?;
    Ok(v.iter().filter_map(|e| {
        let s = |k: &str| e[k].as_str().filter(|s| !s.is_empty()).map(String::from);
        let url = if what == "channels" { s("channel_id").or(s("id")).or(s("url").and_then(|u| Some(u.split_once("/channel/")?.1.split('/').next()?.to_string()))).filter(|i| i.starts_with("UC")).map(|i| format!("https://www.youtube.com/channel/{i}")) } else { s("url") };
        Some((s("title").or(s("channel"))?, url?))
    }).collect())
}
/// Последние ролики канала: быстрая лента, а если YouTube её не отдал, обычный список.
pub fn latest(name: &str, url: &str) -> Vec<Video> {
    let id = url.rsplit('/').next().unwrap_or("");
    let rss = || {
        let r = minreq::get(format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}")).with_timeout(6).send().ok().filter(|r| r.status_code == 200)?;
        Some(parse_rss(r.as_str().ok()?)).filter(|v| !v.is_empty())
    };
    let mut v = if id.starts_with("UC") { rss() } else { None }
        .or_else(|| entries(&format!("{}/videos", url.trim_end_matches('/')), 0, 10, &[]).ok().map(|e| e.iter().filter_map(video).collect())).unwrap_or_default();
    for i in &mut v { (i.channel, i.channel_url) = (name.into(), url.into()); }
    v
}
fn parse_rss(x: &str) -> Vec<Video> {
    let cut = |s: &str, a: &str, b: &str| s.split_once(a).and_then(|p| p.1.split_once(b)).map(|p| p.0.to_string());
    x.split("<entry>").skip(1).filter_map(|e| {
        let id = cut(e, "<yt:videoId>", "</yt:videoId>")?;
        let title = cut(e, "<title>", "</title>")?.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
        Some(Video { url: format!("https://www.youtube.com/watch?v={id}"), id, title, views: cut(e, "views=\"", "\"").and_then(|v| v.parse().ok()), date: cut(e, "<published>", "</published>").map_or(0.0, |d| unix(&d)), ..Default::default() })
    }).collect()
}
/// 2026-12-31T10:20:30+00:00 в секунды.
fn unix(d: &str) -> f64 {
    let n: Vec<i64> = d.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect();
    if n.len() < 6 { return 0.0; }
    let (y, m) = if n[1] <= 2 { (n[0] - 1, n[1] + 9) } else { (n[0], n[1] - 3) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + n[2] - 1 - 719468;
    (days * 86400 + n[3] * 3600 + n[4] * 60 + n[5]) as f64
}

// ---- субтитры

#[derive(Clone, PartialEq, Debug)]
pub struct Cue { pub from: f64, pub to: f64, pub text: String }
fn tracks(j: &Value) -> Vec<Cap> {
    let url = |f: &Value| f.as_array()?.iter().find(|x| x["ext"] == "json3")?["url"].as_str().map(String::from);
    let (own, auto) = (&j["subtitles"], &j["automatic_captions"]);
    let mut out = vec![];
    for (k, f) in own.as_object().into_iter().flatten() {
        if k == "live_chat" { continue; }
        if let Some(u) = url(f) { out.push(Cap { lang: k.clone(), name: f[0]["name"].as_str().unwrap_or(k).into(), url: u }); }
    }
    // Наши языки вперёд, остальные как есть
    let rank = |l: &str| ["ru", "uk", "en"].iter().position(|p| l.split('-').next() == Some(p)).unwrap_or(9);
    out.sort_by_key(|c| rank(&c.lang));
    for (k, f) in auto.as_object().into_iter().flatten() {
        let Some(l) = k.strip_suffix("-orig") else { continue };
        if let Some(u) = url(f) { out.push(Cap { lang: l.into(), name: format!("{l}, распознано автоматически"), url: u }); }
    }
    for (l, n) in [("ru", "Русский, автоперевод"), ("uk", "Українська, автопереклад"), ("en", "English, автоперевод")] {
        if out.iter().any(|c| c.lang.split('-').next() == Some(l)) { continue; }
        if let Some(u) = url(&auto[l]) { out.push(Cap { lang: l.into(), name: n.into(), url: u }); }
    }
    out
}
pub fn captions(url: &str) -> Result<Vec<Cue>, String> {
    let r = minreq::get(url).with_timeout(15).send().map_err(|e| e.to_string())?;
    if r.status_code == 429 { return Err("YouTube сейчас не отдаёт этот перевод, попробуй другую дорожку".into()); }
    let j: Value = serde_json::from_slice(r.as_bytes()).map_err(|_| format!("субтитры не пришли, ответ {}", r.status_code))?;
    Ok(cues(&j))
}
fn cues(j: &Value) -> Vec<Cue> {
    let mut v: Vec<Cue> = j["events"].as_array().into_iter().flatten().filter_map(|e| {
        let text: String = e["segs"].as_array()?.iter().filter_map(|s| s["utf8"].as_str()).collect();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace(['\u{200b}', '\u{feff}'], "");
        let from = e["tStartMs"].as_f64()? / 1000.0;
        (!text.is_empty()).then(|| Cue { from, to: from + e["dDurationMs"].as_f64().unwrap_or(3000.0) / 1000.0, text })
    }).collect();
    v.sort_by(|a, b| a.from.total_cmp(&b.from));
    v.dedup_by(|b, a| a.text == b.text && b.from < a.to + 0.05 && { a.to = a.to.max(b.to); true });
    v
}
/// Что показывать в этот миг: не больше двух последних реплик.
pub fn say(c: &[Cue], t: f64) -> Vec<String> {
    let end = c.partition_point(|c| c.from <= t);
    let mut v: Vec<String> = c[end.saturating_sub(12)..end].iter().filter(|c| t < c.to).map(|c| c.text.clone()).collect();
    v.drain(..v.len().saturating_sub(2));
    v
}

pub fn load(s: &Source, from: usize, account: &str) -> Result<Vec<Video>, String> {
    match s {
        Source::Feed { url, .. } => feed(url, account, from),
        Source::Search(q) => flat(&format!("ytsearch{}:{q}", from + PAGE), from),
        Source::Home(Some((id, title))) => mix(id, title, from),
        Source::Home(None) => flat(&format!("ytsearch{}:популярные клипы", from + PAGE), from),
        Source::Channel { name, url } => flat(&format!("{}/videos", url.trim_end_matches('/')), from).map(|mut v| {
            for i in &mut v { if i.channel.is_empty() { (i.channel, i.channel_url) = (name.clone(), url.clone()); } }
            v
        }),
        Source::History | Source::List(_) | Source::Subs => Ok(vec![]),
    }
}
/// Похожее: подборка самого YouTube, а если её нет, поиск по названию.
pub fn mix(id: &str, title: &str, from: usize) -> Result<Vec<Video>, String> {
    let other = |v: Vec<Video>| -> Vec<Video> { v.into_iter().filter(|v| v.id != id).collect() };
    let m = flat(&format!("https://www.youtube.com/watch?v={id}&list=RD{id}"), from).map(other).unwrap_or_default();
    if m.len() > 3 || title.is_empty() { return Ok(m); }
    flat(&format!("ytsearch{}:{title}", from + PAGE), from).map(other)
}
fn video(v: &Value) -> Option<Video> {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    // Каналы и плейлисты тоже попадают в поиск, играть там нечего
    if !s("url").contains("/watch") && !s("url").contains("/shorts/") { return None; }
    let id = s("id");
    Some(Video { url: format!("https://www.youtube.com/watch?v={id}"), id, title: s("title"), channel: s("channel"), channel_url: s("channel_url"), secs: v["duration"].as_f64(), views: v["view_count"].as_u64(), date: v["timestamp"].as_f64().unwrap_or(0.0), at: 0.0 })
}
/// Примерно в четверти случаев YouTube выдаёт адрес, по которому качается только начало, а дальше всегда 403.
/// Поэтому просим кусочек из середины и, если не дали, берём другой адрес.
pub fn streams(url: &str, height: u32) -> Result<Streams, String> {
    let mut last = resolve(url, height)?;
    for _ in 0..4 {
        if last.1 { break; }
        last = resolve(url, height)?;
    }
    Ok(last.0)
}
fn whole(f: &Value) -> bool {
    let (Some(u), Some(n)) = (f["url"].as_str(), f["filesize"].as_u64().or(f["filesize_approx"].as_u64())) else { return true };
    if !u.contains("/videoplayback") { return true; }
    let r = minreq::get(u).with_header("Range", format!("bytes={}-{}", n / 2, n / 2 + 500)).with_timeout(5).send();
    !r.is_ok_and(|r| r.status_code == 403)
}
fn resolve(url: &str, height: u32) -> Result<(Streams, bool), String> {
    let d = run(&["-j", "--no-playlist", "-f", "bv*+ba/b", "-S", &format!("res:{height},vcodec:h264"), "--", url])?;
    let j: Value = serde_json::from_slice(d.split(|&b| b == b'\n').next().unwrap_or(&d)).map_err(|e| e.to_string())?;
    let parts = j["requested_formats"].as_array();
    let v = parts.and_then(|p| p.first()).unwrap_or(&j);
    let n = |k: &str| v[k].as_f64();
    let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
    let secs = j["duration"].as_f64().filter(|d| *d > 0.0);
    let d = s("upload_date");
    let good = parts.map_or_else(|| whole(&j), |p| p.iter().all(whole));
    Ok((Streams {
        info: Video { id: s("id"), url: url.into(), title: s("title"), channel: s("channel"), channel_url: s("channel_url"), secs, views: j["view_count"].as_u64(), at: 0.0, date: 0.0 },
        date: if d.len() == 8 && d.is_ascii() { format!("{}.{}.{}", &d[6..], &d[4..6], &d[..4]) } else { String::new() },
        video: v["url"].as_str().ok_or("нет адреса видео")?.into(),
        audio: parts.and_then(|p| p.get(1)).and_then(|a| a["url"].as_str()).map(Into::into),
        w: n("width").unwrap_or(16.0), h: n("height").unwrap_or(9.0), fps: n("fps").unwrap_or(30.0), secs, caps: tracks(&j),
    }, good))
}
pub fn thumb(id: &str) -> Option<Vec<u8>> {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') { return None; }
    let r = minreq::get(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")).with_timeout(10).send().ok()?;
    (r.status_code == 200).then(|| r.into_bytes())
}
/// Подсказки, которые YouTube показывает под строкой поиска.
pub fn suggest(q: &str) -> Vec<String> {
    let enc: String = q.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let go = || -> Option<Vec<String>> {
        let r = minreq::get(format!("https://suggestqueries.google.com/complete/search?client=firefox&ds=yt&oe=utf-8&q={enc}")).with_timeout(4).send().ok()?;
        let j: Value = serde_json::from_slice(r.as_bytes()).ok()?;
        Some(j[1].as_array()?.iter().filter_map(|s| s.as_str().map(Into::into)).take(8).collect())
    };
    go().unwrap_or_default()
}

/// Кусок ролика из базы SponsorBlock.
#[derive(Clone, PartialEq, Debug)]
pub struct Skip { pub kind: String, pub from: f64, pub to: f64 }
/// Что умеем пропускать: имя в SponsorBlock, название, пояснение, как писать в сообщении.
pub const KINDS: [(&str, &str, &str, &str); 6] = [
    ("sponsor", "Реклама спонсоров", "оплаченные вставки внутри ролика", "реклама"),
    ("selfpromo", "Самореклама", "мерч, донаты, свои проекты", "самореклама"),
    ("interaction", "«Подпишись и поставь лайк»", "просьбы и напоминания", "просьба подписаться"),
    ("intro", "Заставки", "вступления без содержания", "заставка"),
    ("outro", "Концовки", "титры и финальные карточки", "концовка"),
    ("music_offtopic", "Разговоры в клипах", "всё, что в клипе не музыка", "не музыка"),
];
/// Серверу уходят только первые 4 знака хеша: он отвечает сразу за сотню роликов и не знает, какой нужен.
pub fn skips(id: &str, secs: f64) -> Vec<Skip> {
    use sha2::Digest;
    let h = sha2::Sha256::digest(id.as_bytes());
    let kinds = KINDS.map(|k| format!("%22{}%22", k.0)).join(",");
    let url = format!("https://sponsor.ajay.app/api/skipSegments/{:02x}{:02x}?categories=%5B{kinds}%5D&actionTypes=%5B%22skip%22%5D", h[0], h[1]);
    minreq::get(url).with_timeout(10).send().ok().and_then(|r| serde_json::from_slice(r.as_bytes()).ok()).map(|j| parse_skips(&j, id, secs)).unwrap_or_default()
}
fn parse_skips(j: &Value, id: &str, secs: f64) -> Vec<Skip> {
    let Some(v) = j.as_array().and_then(|a| a.iter().find(|v| v["videoID"] == id)) else { return vec![] };
    let mut out: Vec<Skip> = v["segments"].as_array().into_iter().flatten().filter_map(|s| {
        // Ролик с тех пор могли перемонтировать, тогда метки уже врут
        let d = s["videoDuration"].as_f64().unwrap_or(0.0);
        if d > 0.0 && (d - secs).abs() > 5.0 { return None; }
        let (from, to) = (s["segment"][0].as_f64()?, s["segment"][1].as_f64()?);
        (to - from >= 1.0).then(|| Skip { kind: s["category"].as_str().unwrap_or("").into(), from, to })
    }).collect();
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}
/// Если в этот миг идёт ненужный кусок, возвращает его и место, где он кончается вместе с примыкающими.
pub fn skip_at<'a>(all: &'a [Skip], on: &[String], t: f64) -> Option<(&'a Skip, f64)> {
    let inside = |t: f64| all.iter().filter(move |s| on.contains(&s.kind) && t >= s.from && t < s.to - 0.7).max_by(|a, b| a.to.total_cmp(&b.to));
    let first = inside(t)?;
    let mut to = first.to;
    while let Some(s) = inside(to + 0.3) { to = s.to; }
    Some((first, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn links() {
        for u in ["https://www.youtube.com/watch?v=aqz-KE-bpKQ&t=5", "https://youtu.be/aqz-KE-bpKQ?si=x", "https://youtube.com/shorts/aqz-KE-bpKQ", "https://www.youtube.com/watch?list=RD&v=aqz-KE-bpKQ"] { assert_eq!(by_url(u).id, "aqz-KE-bpKQ", "{u}"); }
        assert_eq!((by_url("https://vimeo.com/1").id, by_url("https://vimeo.com/1").url), (String::new(), "https://vimeo.com/1".into()));
    }
    #[test] fn rss_and_dates() {
        let v = parse_rss("<title>ch</title><entry><yt:videoId>abc</yt:videoId><title>A &amp; B</title><published>2026-12-31T10:20:30+00:00</published><media:statistics views=\"42\"/></entry><entry>broken</entry>");
        assert_eq!((v.len(), v[0].title.as_str(), v[0].views, v[0].date), (1, "A & B", Some(42), 1798712430.0));
        assert_eq!((unix("1970-01-01T00:00:00Z"), unix("2024-02-29T00:00:00Z")), (0.0, 1709164800.0));
    }
    #[test] fn captions() {
        let c = cues(&json!({"events": [{"tStartMs": 0, "dDurationMs": 9000}, {"tStartMs": 1000, "dDurationMs": 2000, "segs": [{"utf8": "при"}, {"utf8": "вет\n"}]}, {"tStartMs": 2000, "dDurationMs": 5, "segs": [{"utf8": "\n"}]},
            {"tStartMs": 2500, "dDurationMs": 2000, "segs": [{"utf8": "мир"}]}, {"tStartMs": 4500, "dDurationMs": 1000, "segs": [{"utf8": "мир"}]}]}));
        assert_eq!(c.len(), 2);
        assert_eq!((say(&c, 0.5).len(), say(&c, 1.5), say(&c, 2.7), say(&c, 5.0), say(&c, 9.0).len()), (0, vec!["привет".into()], vec!["привет".to_string(), "мир".into()], vec!["мир".to_string()], 0));
        let t = tracks(&json!({"subtitles": {"ar": [{"ext": "json3", "url": "a", "name": "Arabic"}], "ru": [{"ext": "json3", "url": "r", "name": "Russian"}], "live_chat": [{"ext": "json3", "url": "x"}]},
            "automatic_captions": {"en-orig": [{"ext": "json3", "url": "o"}], "ru": [{"ext": "json3", "url": "t"}], "uk": [{"ext": "json3", "url": "u"}], "de": [{"ext": "json3", "url": "d"}]}}));
        assert_eq!(t.iter().map(|c| c.url.as_str()).collect::<Vec<_>>(), ["r", "a", "o", "u"]);
    }
    #[test] fn skipping() {
        let j = json!([{"videoID": "other", "segments": [{"category": "sponsor", "segment": [0, 9]}]}, {"videoID": "me", "segments": [
            {"category": "intro", "segment": [20.0, 30.0], "videoDuration": 100.0},
            {"category": "sponsor", "segment": [10.0, 20.0], "videoDuration": 0},
            {"category": "sponsor", "segment": [50.0, 60.0], "videoDuration": 300.0},
            {"category": "sponsor", "segment": [70.0, 70.0]}]}]);
        let s = parse_skips(&j, "me", 101.0);
        assert_eq!(s.iter().map(|s| (s.from, s.to)).collect::<Vec<_>>(), [(10.0, 20.0), (20.0, 30.0)]);
        let (ad, all) = (vec!["sponsor".to_string()], vec!["sponsor".to_string(), "intro".to_string()]);
        assert_eq!(skip_at(&s, &ad, 12.0).unwrap().1, 20.0);
        assert_eq!(skip_at(&s, &all, 12.0).unwrap().1, 30.0);
        assert!(skip_at(&s, &ad, 25.0).is_none() && skip_at(&s, &ad, 9.9).is_none() && skip_at(&s, &[], 12.0).is_none());
    }
}

#[cfg(test)]
mod net {
    /// Ходит в сеть: cargo test --release -- --ignored --nocapture
    #[test] #[ignore] fn addresses() {
        let go = |id: &'static str| std::thread::spawn(move || {
            let t = std::time::Instant::now();
            let (s, good) = super::resolve(&format!("https://www.youtube.com/watch?v={id}"), 480).unwrap();
            drop(s);
            let s = super::streams(&format!("https://www.youtube.com/watch?v={id}"), 480).unwrap();
            let r = minreq::get(&s.video).with_header("Range", "bytes=3000000-3000500").with_timeout(5).send().unwrap();
            println!("{id}: первый адрес {}, итог {} за {:.1} с", if good { "целый" } else { "ПЛОХОЙ" }, r.status_code, t.elapsed().as_secs_f64());
            assert_eq!(r.status_code, 206);
        });
        for _ in 0..3 { let h: Vec<_> = ["0e3GPea1Tyg", "aqz-KE-bpKQ", "kJQP7kiw5Fk"].map(go).into(); for h in h { h.join().unwrap(); } }
    }
}
