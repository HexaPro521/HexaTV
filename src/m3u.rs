//! The list of channels. A list can have a hundred thousand of them, so all their words are in one long text.

use std::collections::HashMap;
use std::ops::Range;

type Part = Range<u32>;

#[derive(Clone, Debug)]
pub struct Channel {
    name: Part,
    /// What the guide calls it.
    id: Part,
    url: Part,
    /// Some servers only answer to a program of this name.
    agent: Part,
    /// Number in `List::groups`.
    pub group: u32,
}

#[derive(Clone, Default)]
pub struct List {
    text: String,
    /// The names in small letters, one after the other, for the search.
    small: String,
    small_at: Vec<u32>,
    pub channels: Vec<Channel>,
    pub groups: Vec<String>,
    /// The guide that the list itself names.
    pub guide: Option<String>,
}

fn attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = line[from..].find(key) {
        let at = from + i;
        from = at + key.len();
        let before = at == 0 || line.as_bytes()[at - 1].is_ascii_whitespace();
        if before && let Some(rest) = line[from..].strip_prefix("=\"") {
            return rest.split('"').next().map(str::trim);
        }
    }
    None
}
/// The name follows the first comma that is not inside quotes.
fn title(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => return line[i + 1..].trim(),
            _ => {}
        }
    }
    line.rsplit(',').next().unwrap_or("").trim()
}
/// Whether this is an address that a player may open.
pub fn is_address(t: &str) -> bool {
    let t = t.trim_start();
    ["http://", "https://"].iter().any(|s| t.len() > s.len() && t.is_char_boundary(s.len()) && t[..s.len()].eq_ignore_ascii_case(s))
}

impl List {
    /// Adds what is in a list file, after what is there already.
    pub fn add(&mut self, file: &str) -> usize {
        let before = self.channels.len();
        let mut groups: HashMap<String, u32> = self.groups.iter().enumerate().map(|(i, g)| (g.clone(), i as u32)).collect();
        let (mut info, mut group, mut agent) = (None::<&str>, None::<&str>, "");
        for line in file.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.starts_with("#EXTM3U") {
                let g = attr(line, "url-tvg").or(attr(line, "x-tvg-url")).and_then(|g| g.split(',').next()).filter(|g| is_address(g));
                self.guide = self.guide.take().or(g.map(str::to_string));
            } else if line.starts_with("#EXTINF") {
                info = Some(line);
            } else if let Some(g) = line.strip_prefix("#EXTGRP:") {
                group = Some(g.trim());
            } else if let Some(o) = line.strip_prefix("#EXTVLCOPT:") {
                agent = o.trim().strip_prefix("http-user-agent=").unwrap_or(agent);
            } else if !line.is_empty() && !line.starts_with('#') {
                // Room for four billion letters; whatever comes after that is left out.
                if is_address(line) && self.text.len() + line.len() + 100_000 < u32::MAX as usize {
                    let i = info.unwrap_or("");
                    let name = Some(title(i)).filter(|n| !n.is_empty()).or(attr(i, "tvg-name")).filter(|n| !n.is_empty()).unwrap_or(line);
                    let group = attr(i, "group-title").filter(|g| !g.is_empty()).or(group).unwrap_or("Other").split(';').next().unwrap_or("Other").trim();
                    let next = self.groups.len() as u32;
                    let group = *groups.entry(group.to_string()).or_insert_with(|| {
                        self.groups.push(group.to_string());
                        next
                    });
                    self.small_at.push(self.small.len() as u32);
                    self.small.extend(name.chars().flat_map(char::to_lowercase));
                    self.small.push('\n');
                    let c = Channel { name: self.put(name), id: self.put(attr(i, "tvg-id").unwrap_or("")), url: self.put(line), agent: self.put(attr(i, "user-agent").unwrap_or(agent)), group };
                    self.channels.push(c);
                }
                (info, group, agent) = (None, None, "");
            }
        }
        self.channels.len() - before
    }
    fn put(&mut self, t: &str) -> Part {
        let from = self.text.len() as u32;
        self.text.push_str(t);
        from..self.text.len() as u32
    }
    fn get(&self, p: &Part) -> &str {
        &self.text[p.start as usize..p.end as usize]
    }
    pub fn len(&self) -> usize {
        self.channels.len()
    }
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }
    pub fn name(&self, i: usize) -> &str {
        self.get(&self.channels[i].name)
    }
    pub fn id(&self, i: usize) -> &str {
        self.get(&self.channels[i].id)
    }
    pub fn url(&self, i: usize) -> &str {
        self.get(&self.channels[i].url)
    }
    pub fn agent(&self, i: usize) -> &str {
        self.get(&self.channels[i].agent)
    }
    /// Whether all words are in the name. The words have to be in small letters.
    pub fn has(&self, i: usize, words: &[&str]) -> bool {
        let end = self.small_at.get(i + 1).map_or(self.small.len(), |e| *e as usize);
        let name = &self.small[self.small_at[i] as usize..end];
        words.iter().all(|w| name.contains(w))
    }
}

/// Another form of the same channel: many servers have each as `.ts` and as `.m3u8`, and players often know only one.
pub fn other_form(url: &str) -> Option<String> {
    let (path, rest) = url.split_at(url.find(['?', '#']).unwrap_or(url.len()));
    if let Some(p) = path.strip_suffix(".ts") {
        return Some(format!("{p}.m3u8{rest}"));
    }
    // http://server/name/password/123
    let parts: Vec<&str> = path.split('/').collect();
    let number = parts.last().is_some_and(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit()));
    (number && (parts.len() == 6 || parts.len() == 7 && parts[3] == "live")).then(|| {
        let from = if parts.len() == 7 { 4 } else { 3 };
        format!("{}/live/{}.m3u8{rest}", parts[..3].join("/"), parts[from..].join("/"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_list() {
        let mut l = List::default();
        let n = l.add("\u{feff}#EXTM3U x-tvg-url=\"http://g.example/e.xml.gz,http://other\"\r\n#EXTINF:-1 tvg-id=\"One.us\" group-title=\"News, World;More\" tvg-logo=\"x\",One, the first\r\n#EXTVLCOPT:http-user-agent=Box/1\r\nhttp://a.example/1.m3u8\r\n\r\n#EXTINF:-1,Zwei Ü\n#EXTGRP:Sport\nhttps://a.example/2.ts\nrtmp://no\n#EXTINF:-1,\nhttp://a.example/3");
        assert_eq!((n, l.len()), (3, 3));
        assert_eq!((l.name(0), l.id(0), l.url(0), l.agent(0)), ("One, the first", "One.us", "http://a.example/1.m3u8", "Box/1"));
        assert_eq!((l.name(1), l.agent(1), l.groups[l.channels[1].group as usize].as_str()), ("Zwei Ü", "", "Sport"));
        assert_eq!(l.name(2), "http://a.example/3");
        assert_eq!((l.groups.clone(), l.guide.as_deref()), (vec!["News, World".into(), "Sport".into(), "Other".into()], Some("http://g.example/e.xml.gz")));
        assert!(l.has(1, &["ü", "zw"]) && !l.has(1, &["one"]) && !l.has(0, &["zw"]));
    }
    #[test]
    fn other_forms() {
        assert_eq!(other_form("http://s:80/live/me/pw/12.ts").as_deref(), Some("http://s:80/live/me/pw/12.m3u8"));
        assert_eq!(other_form("http://s:80/me/pw/12?x=1").as_deref(), Some("http://s:80/live/me/pw/12.m3u8?x=1"));
        assert_eq!(other_form("http://s/live/me/pw/12").as_deref(), Some("http://s/live/me/pw/12.m3u8"));
        assert_eq!(other_form("http://s/a/b.m3u8"), None);
    }
    #[test]
    fn a_hundred_thousand_channels() {
        use std::fmt::Write;
        let mut t = String::from("#EXTM3U\n");
        for i in 0..100_000 {
            writeln!(t, "#EXTINF:-1 tvg-id=\"c{i}\" tvg-logo=\"http://logo.example/{i}.png\" group-title=\"Group {}\",Channel {i} HD\nhttp://s.example/live/me/pw/{i}.ts", i % 300).unwrap();
        }
        let s = std::time::Instant::now();
        let mut l = List::default();
        assert_eq!(l.add(&t), 100_000);
        let read = s.elapsed();
        let s = std::time::Instant::now();
        assert_eq!((0..l.len()).filter(|i| l.has(*i, &["99999"])).count(), 1);
        println!("read {read:?}, search {:?}, {} MB", s.elapsed(), (l.text.len() + l.small.len() + l.len() * size_of::<Channel>()) >> 20);
        assert!(read.as_secs() < 3 && s.elapsed().as_millis() < 500);
    }
}
