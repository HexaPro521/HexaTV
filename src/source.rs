//! Where channels come from: a link to a list, or the server, name and password of a provider.

use crate::m3u::is_address;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub name: String,
    pub list: String,
    /// Empty: the one that the list names.
    pub guide: String,
}

fn decode(t: &str) -> String {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                out.push(hex(b[i + 1]).unwrap() * 16 + hex(b[i + 2]).unwrap());
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn encode(t: &str) -> String {
    t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// What was filled in, on this screen or on a phone.
#[derive(Clone, Default)]
pub struct Form {
    pub name: String,
    pub list: String,
    pub guide: String,
    pub server: String,
    pub user: String,
    pub password: String,
}
impl Form {
    /// From a web page: `name=..&list=..`
    pub fn from_page(body: &str) -> Form {
        let mut f = Form::default();
        for (k, v) in body.split('&').filter_map(|p| p.split_once('=')) {
            let v: String = decode(v).trim().chars().filter(|c| !c.is_control()).take(4000).collect();
            match k {
                "name" => f.name = v,
                "list" => f.list = v,
                "guide" => f.guide = v,
                "server" => f.server = v,
                "user" => f.user = v,
                "password" => f.password = v,
                _ => {}
            }
        }
        f
    }
    pub fn source(&self) -> Result<Source, String> {
        let full = |t: &str| if t.trim().is_empty() || t.contains("://") { t.trim().to_string() } else { format!("http://{}", t.trim()) };
        let (mut list, mut guide) = (full(&self.list), full(&self.guide));
        if list.is_empty() {
            let server = full(&self.server).trim_end_matches('/').to_string();
            if server.is_empty() || self.user.trim().is_empty() || self.password.trim().is_empty() {
                return Err("Fill in the link, or the server, user name and password.".into());
            }
            let who = format!("username={}&password={}", encode(self.user.trim()), encode(self.password.trim()));
            list = format!("{server}/get.php?{who}&type=m3u_plus&output=m3u8");
            if guide.is_empty() {
                guide = format!("{server}/xmltv.php?{who}");
            }
        }
        if !is_address(&list) || !guide.is_empty() && !is_address(&guide) {
            return Err("A link has to start with http:// or https://".into());
        }
        let host = |u: &str| u.split('/').nth(2).unwrap_or("").rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_string();
        let name = if self.name.trim().is_empty() { host(&list) } else { self.name.trim().to_string() };
        Ok(Source { name, list, guide })
    }
}

/// The port of the page for phones, if that one is free.
pub const PORT: u16 = 47810;
/// The page that a phone gets. MARK is where a message goes.
pub const PAGE: &str = include_str!("setup.html");
pub const SENT: &str = "<p class=ok>Sent. Look at the TV. You can add another one here.</p>";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_from_a_phone() {
        let s = Form::from_page("name=My+TV&list=https%3A%2F%2Fa.example%2Fget%3Fx%3D1%26y%3D%C3%BC&guide=&server=").source().unwrap();
        assert_eq!((s.name.as_str(), s.list.as_str(), s.guide.as_str()), ("My TV", "https://a.example/get?x=1&y=ü", ""));
        let s = Form { list: " a.example:80/x.m3u ".into(), ..Default::default() }.source().unwrap();
        assert_eq!((s.name.as_str(), s.list.as_str()), ("a.example", "http://a.example:80/x.m3u"));
        assert!(Form { list: "file:///etc/x".into(), ..Default::default() }.source().is_err());
        assert!(Form::default().source().is_err());
        let _ = Form::from_page("list=%&guide=%E&%=%&=").source();
    }
    #[test]
    fn a_login() {
        let s = Form { server: "tv.example:8080/".into(), user: "me".into(), password: "a&b".into(), ..Default::default() }.source().unwrap();
        assert_eq!(s.list, "http://tv.example:8080/get.php?username=me&password=a%26b&type=m3u_plus&output=m3u8");
        assert_eq!(s.guide, "http://tv.example:8080/xmltv.php?username=me&password=a%26b");
    }
}
