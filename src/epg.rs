//! The guide: what is on, from an XMLTV file. Guides can be hundreds of megabytes, so the file is read in pieces and
//! only what belongs to a channel of the list, and is not over for long or far away, is kept.

use crate::m3u::List;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;

/// Seconds since 1970, in 32 bits: enough until the year 2106.
pub type Time = u32;
const BACK: Time = 3 * 3600;
const AHEAD: Time = 48 * 3600;
/// No entry is longer than this. Without a limit a broken file would fill the memory.
const LONGEST: usize = 1 << 20;
const PER_CHANNEL: usize = 400;

#[derive(Clone, Debug)]
pub struct Show {
    pub from: Time,
    pub to: Time,
    pub title: Rc<str>,
    pub about: Rc<str>,
}

#[derive(Default)]
pub struct Guide {
    /// By the id of the channel, in small letters.
    shows: HashMap<Rc<str>, Vec<Show>>,
    /// The guide's id for each channel of the list.
    of: Vec<Option<Rc<str>>>,
}
impl Guide {
    pub fn shows(&self, channel: usize) -> &[Show] {
        self.of.get(channel).and_then(|o| o.as_ref()).and_then(|id| self.shows.get(id)).map_or(&[], |s| s)
    }
    /// Moves all times, for guides that are an hour off.
    pub fn shift(&mut self, by: i64) {
        let to = |t: Time| (t as i64 + by).max(0) as Time;
        self.shows.values_mut().flatten().for_each(|s| (s.from, s.to) = (to(s.from), to(s.to)));
    }
    /// What is on, and what comes after.
    pub fn now(&self, channel: usize, t: Time) -> (Option<&Show>, Option<&Show>) {
        let s = self.shows(channel);
        let next = s.partition_point(|s| s.from <= t);
        (next.checked_sub(1).map(|i| &s[i]).filter(|s| s.to > t), s.get(next))
    }
    /// Channels that have something in the guide.
    pub fn known(&self) -> usize {
        self.of.iter().flatten().filter(|id| self.shows.contains_key(*id)).count()
    }
}

/// Reads a guide piece by piece.
pub struct Reader {
    unzip: Option<flate2::write::MultiGzDecoder<Vec<u8>>>,
    started: bool,
    buf: Vec<u8>,
    now: Time,
    /// Ids and names the list knows, and the channels that have them.
    ids: HashMap<String, Vec<u32>>,
    names: HashMap<String, Vec<u32>>,
    guide: Guide,
    last: (Rc<str>, Rc<str>),
}

/// A name without what differs between lists: case, spaces and signs, and the quality.
fn plain(name: &str) -> String {
    let words: Vec<String> = name.split(['[', '(']).next().unwrap_or("").to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty() && !["hd", "fhd", "uhd", "sd", "4k", "hevc", "1080p", "720p", "raw"].contains(w)).map(str::to_string).collect();
    words.concat()
}

impl Reader {
    pub fn new(list: &List, now: Time) -> Reader {
        let (mut ids, mut names) = (HashMap::<String, Vec<u32>>::new(), HashMap::<String, Vec<u32>>::new());
        for i in 0..list.len() {
            if !list.id(i).is_empty() {
                ids.entry(list.id(i).to_lowercase()).or_default().push(i as u32);
            }
            names.entry(plain(list.name(i))).or_default().push(i as u32);
        }
        names.remove("");
        let guide = Guide { shows: HashMap::new(), of: vec![None; list.len()] };
        let none: Rc<str> = "".into();
        Reader { unzip: None, started: false, buf: vec![], now, ids, names, guide, last: (none.clone(), none) }
    }
    pub fn feed(&mut self, piece: &[u8]) -> Result<(), String> {
        if !self.started && !piece.is_empty() {
            self.started = true;
            if piece[0] == 0x1f {
                self.unzip = Some(flate2::write::MultiGzDecoder::new(vec![]));
            }
        }
        // Zipped pieces can become a thousand times larger, so they go in small.
        for p in piece.chunks(if self.unzip.is_some() { 4096 } else { 1 << 16 }) {
            match &mut self.unzip {
                Some(z) => {
                    z.write_all(p).map_err(|_| "The guide is damaged.".to_string())?;
                    self.buf.append(z.get_mut());
                }
                None => self.buf.extend_from_slice(p),
            }
            self.read();
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<Guide, String> {
        if let Some(z) = self.unzip.take() {
            self.buf.extend(z.finish().map_err(|_| "The guide ends too early.".to_string())?);
            self.read();
        }
        for s in self.guide.shows.values_mut() {
            s.sort_by_key(|s| s.from);
            s.dedup_by_key(|s| s.from);
            // Without an end, a show lasts until the next one.
            for i in 0..s.len() {
                let next = s.get(i + 1).map_or(s[i].from + 3600, |n| n.from);
                if s[i].to <= s[i].from || s[i].to > next && i + 1 < s.len() {
                    s[i].to = next;
                }
            }
            s.shrink_to_fit();
        }
        Ok(self.guide)
    }
    fn read(&mut self) {
        let mut buf = std::mem::take(&mut self.buf);
        let mut at = 0;
        while let Some(i) = find(&buf[at..], b"<") {
            at += i;
            let rest = &buf[at..];
            // Not enough to know what this is.
            if rest.len() < 12 {
                break;
            }
            let (end, show): (&[u8], bool) = if rest.starts_with(b"<programme") { (b"</programme>", true) } else if rest.starts_with(b"<channel") { (b"</channel>", false) } else {
                at += 1;
                continue;
            };
            let Some(n) = find(rest, end) else {
                if rest.len() > LONGEST {
                    at += 1;
                    continue;
                }
                break;
            };
            let e = String::from_utf8_lossy(&rest[..n]);
            if show { self.show(&e) } else { self.channel(&e) }
            at += n + end.len();
        }
        if find(&buf[at..], b"<").is_none() {
            at = buf.len();
        }
        buf.drain(..at);
        self.buf = buf;
    }
    fn channel(&mut self, e: &str) {
        let Some(id) = value(e, "id").map(|i| text(i).to_lowercase()) else { return };
        let key: Rc<str> = id.as_str().into();
        if let Some(c) = self.ids.get(&id) {
            c.iter().for_each(|c| self.guide.of[*c as usize] = Some(key.clone()));
        }
        // By name only where the id led nowhere.
        for n in e.split("<display-name").skip(1) {
            let n = n.split_once('>').map_or("", |n| n.1).split("</").next().unwrap_or("");
            for c in self.names.get(&plain(&text(n))).into_iter().flatten() {
                self.guide.of[*c as usize].get_or_insert(key.clone());
            }
        }
    }
    fn show(&mut self, e: &str) {
        let Some(id) = value(e, "channel").map(|i| text(i).to_lowercase()) else { return };
        let Some(from) = value(e, "start").and_then(time) else { return };
        let to = value(e, "stop").and_then(time).unwrap_or(0);
        if to.max(from + 60) < self.now.saturating_sub(BACK) || from > self.now + AHEAD {
            return;
        }
        let key = match self.guide.shows.get_key_value(id.as_str()) {
            Some((k, v)) if v.len() < PER_CHANNEL => k.clone(),
            Some(_) => return,
            None => {
                // Some guides have the shows of a channel without naming the channel first.
                if let Some(c) = self.ids.get(&id) {
                    let key: Rc<str> = id.as_str().into();
                    for c in c {
                        self.guide.of[*c as usize].get_or_insert(key.clone());
                    }
                    key
                } else if let Some(k) = self.guide.of.iter().flatten().find(|k| ***k == *id) {
                    k.clone()
                } else {
                    return;
                }
            }
        };
        let inside = |tag: &str| e.split_once(tag).and_then(|r| r.1.split_once('>')).filter(|r| !r.0.ends_with('/')).map_or(String::new(), |r| text(r.1.split("</").next().unwrap_or("")));
        // Most guides repeat themselves a lot.
        let same = |was: &mut Rc<str>, new: String| {
            if **was != *new {
                *was = new.into();
            }
            was.clone()
        };
        let title = same(&mut self.last.0, inside("<title"));
        let about = same(&mut self.last.1, inside("<desc").chars().take(400).collect());
        self.guide.shows.entry(key).or_default().push(Show { from, to, title, about });
    }
}

fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    let mut at = 0;
    while let Some(i) = b[at..].iter().position(|c| *c == what[0]) {
        at += i;
        if b[at..].starts_with(what) {
            return Some(at);
        }
        at += 1;
    }
    None
}
/// An attribute in the first tag of an entry.
fn value<'a>(e: &'a str, key: &str) -> Option<&'a str> {
    let tag = e.split('>').next()?;
    let mut from = 0;
    while let Some(i) = tag[from..].find(key) {
        let at = from + i;
        from = at + key.len();
        if tag.as_bytes()[at.max(1) - 1].is_ascii_whitespace() && let Some(r) = tag[from..].trim_start().strip_prefix('=') {
            let r = r.trim_start();
            let q = r.chars().next().filter(|q| *q == '"' || *q == '\'')?;
            return r[1..].split(q).next();
        }
    }
    None
}
/// Text without the signs that XML needs.
fn text(t: &str) -> String {
    let t = t.trim();
    let t = t.strip_prefix("<![CDATA[").map_or(t, |t| t.trim_end_matches("]]>"));
    if !t.contains('&') {
        return t.trim().to_string();
    }
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let c = rest.find(';').filter(|e| *e < 12).and_then(|e| {
            let c = match &rest[1..e] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                n => n.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16)).or_else(|| n.strip_prefix('#').map(str::parse))?.ok().and_then(char::from_u32)?,
            };
            Some((c, e))
        });
        match c {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}
/// `20261227183000 +0100`
fn time(t: &str) -> Option<Time> {
    let t = t.trim();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let n = |a: usize, b: usize| if b <= digits { t[a..b].parse::<i64>().ok() } else { Some(0) };
    if digits < 8 {
        return None;
    }
    let (y, m, d) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    let (hour, min, sec) = (n(8, 10)?, n(10, 12)?, n(12, 14)?);
    // Days since 1970, after Howard Hinnant.
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let mut s = (era * 146_097 + doe - 719_468) * 86_400 + hour * 3600 + min * 60 + sec;
    let zone = t[digits..].trim();
    if zone.len() >= 5 && zone.is_ascii() && let Ok(z) = zone[1..5].parse::<i64>() {
        let z = (z / 100 * 60 + z % 100) * 60;
        s += if zone.starts_with('-') { z } else { -z };
    }
    s.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Time = 1_798_394_400; // 2026-12-27 18:00 UTC

    fn list() -> List {
        let mut l = List::default();
        l.add("#EXTINF:-1 tvg-id=\"A.us\",Alpha\nhttp://a\n#EXTINF:-1,Beta News HD (720p)\nhttp://b\n#EXTINF:-1 tvg-id=\"zz\",Gamma\nhttp://c\n#EXTINF:-1 tvg-id=\"a.us\",Alpha 2\nhttp://d");
        l
    }
    const FILE: &str = r#"<?xml version="1.0"?><!DOCTYPE tv><tv>
<channel id="A.us"><display-name>Alpha</display-name></channel>
<channel id="77"><display-name lang="en">BETA-News</display-name><icon src="x"/></channel>
<programme start="20261227190000 +0100" stop="20261227200000 +0100" channel="A.us"><title lang="en">Tom &amp; Jerry &#8211; now</title><desc><![CDATA[Cat <b> mouse]]></desc></programme>
<programme channel="A.us" start="20261227190000 +0000"><title>Later</title></programme>
<programme start="20261227173000" stop="20261227183000" channel="77"><title>Ü news</title><desc/></programme>
<programme start="20251227173000" stop="20251227183000" channel="77"><title>Old</title></programme>
<programme start="20261227173000" stop="20261227183000" channel="nobody"><title>Not ours</title></programme></tv>"#;

    fn check(g: &Guide) {
        let (now, next) = g.now(0, NOW);
        assert_eq!((&*now.unwrap().title, &*now.unwrap().about), ("Tom & Jerry – now", "Cat <b> mouse"));
        assert_eq!((&*next.unwrap().title, next.unwrap().to - next.unwrap().from), ("Later", 3600));
        assert_eq!(&*g.now(1, NOW).0.unwrap().title, "Ü news");
        assert_eq!((g.shows(1).len(), g.shows(2).len(), g.shows(3).len(), g.known(), g.shows.len()), (1, 0, 2, 3, 2));
        assert!(g.now(0, NOW + 1800).0.is_some() && g.now(0, NOW + 9000).0.is_none());
    }
    #[test]
    fn reads_in_pieces_of_any_size() {
        assert_eq!(time("20261227180000 +0000"), Some(NOW));
        for size in [1, 7, 100, 5000] {
            let mut r = Reader::new(&list(), NOW);
            FILE.as_bytes().chunks(size).for_each(|p| r.feed(p).unwrap());
            check(&r.finish().unwrap());
        }
    }
    #[test]
    fn reads_zipped() {
        let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        z.write_all(FILE.as_bytes()).unwrap();
        let z = z.finish().unwrap();
        let mut r = Reader::new(&list(), NOW);
        z.chunks(10).for_each(|p| r.feed(p).unwrap());
        check(&r.finish().unwrap());
        let mut r = Reader::new(&list(), NOW);
        assert!(r.feed(&z[..z.len() / 2]).is_err() || r.finish().is_err());
    }
    #[test]
    fn nonsense_does_no_harm() {
        for t in ["<programme", "<programme start='x' channel='A.us'></programme>", "<programme start=\"2026\" channel=\"a.us\"></programme><channel></channel>&&<<<<", "<channel id=\"&#xFFFFFFFF;&\"></channel>"] {
            let mut r = Reader::new(&list(), NOW);
            r.feed(t.as_bytes()).unwrap();
            r.finish().unwrap();
        }
    }
    /// With a real guide: HEXATV_GUIDE and HEXATV_LIST name the files.
    #[test]
    fn a_real_guide() {
        let (Ok(g), Ok(l)) = (std::env::var("HEXATV_GUIDE"), std::env::var("HEXATV_LIST")) else { return };
        let mut list = List::default();
        list.add(&std::fs::read_to_string(l).unwrap());
        let b = std::fs::read(g).unwrap();
        let s = std::time::Instant::now();
        let mut r = Reader::new(&list, crate::now());
        b.chunks(1 << 16).for_each(|p| r.feed(p).unwrap());
        let g = r.finish().unwrap();
        println!("{} channels, {} with a guide, {} shows, {} MB in {:?}", list.len(), g.known(), g.shows.values().map(Vec::len).sum::<usize>(), b.len() >> 20, s.elapsed());
    }
}
