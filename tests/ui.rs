//! Uses the window off-screen, with lists from a small server and a player that only pretends.

use eframe::egui::{self, Key, Rect, vec2};
use eframe::egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable};
use hexatv::player::{Kind, Player, State};
use hexatv::ui::{App, Device, Group, Pane, Phone};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::rc::Rc;

#[derive(Default)]
struct Seen {
    played: Vec<String>,
    place: Option<Rect>,
    on: bool,
    letter: Option<String>,
}
struct Fake(Rc<RefCell<Seen>>);
impl Player for Fake {
    fn kind(&self) -> Kind {
        Kind::Behind
    }
    fn play(&mut self, url: &str, _: &str) {
        let mut s = self.0.borrow_mut();
        s.played.push(url.into());
        s.on = true;
    }
    fn stop(&mut self) {
        self.0.borrow_mut().on = false;
    }
    fn volume(&mut self, _: f32) {}
    fn state(&mut self) -> State {
        let s = self.0.borrow();
        match s.played.last() {
            Some(u) if s.on => if u.contains("broken") || u.ends_with("/9.ts") { State::Failed("Off the air.".into()) } else { State::Playing },
            _ => State::Idle,
        }
    }
    fn place(&mut self, r: Rect, _: f32) {
        self.0.borrow_mut().place = Some(r);
    }
}
struct Desk(Rc<RefCell<Seen>>);
impl Phone for Desk {
    fn address(&self) -> Result<String, String> {
        Ok("http://192.168.0.20:47810/KWRT".into())
    }
    fn take(&mut self) -> Option<String> {
        self.0.borrow_mut().letter.take()
    }
}

/// Hands out a list of `n` channels and a guide for them, compressed.
fn server(n: usize) -> String {
    let now = hexatv::now() as i64;
    let at = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().format("%Y%m%d%H%M%S +0000").to_string();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", l.local_addr().unwrap());
    let mut list = format!("#EXTM3U url-tvg=\"{host}/guide\"\n");
    let mut guide = String::from("<tv>");
    let topics = ["News", "Sport", "Films", "Children", "Music", "Nature"];
    for i in 1..=n {
        let t = topics[i % 6];
        list += &format!("#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"{t}\",{t} channel {i}\nhttp://tv.example/live/me/pw/{i}.ts\n");
        if i % 5 != 0 && i < 3000 {
            for k in -1..8 {
                let from = now - now % 1800 + k * 2700 + (i as i64 % 3) * 600;
                guide += &format!("<programme start=\"{}\" stop=\"{}\" channel=\"c{i}\"><title>{t} programme number {k}</title><desc>What happens in it, told in a sentence or two.</desc></programme>", at(from), at(from + 2700));
            }
        }
    }
    guide += "</tv>";
    std::thread::spawn(move || {
        for c in l.incoming() {
            let mut c = c.unwrap();
            let mut b = [0; 4096];
            let k = c.read(&mut b).unwrap_or(0);
            let q = String::from_utf8_lossy(&b[..k]).to_string();
            let body = if q.starts_with("GET /list") { &list } else if q.starts_with("GET /guide") { &guide } else { "" };
            assert!(q.to_lowercase().contains("accept-encoding: gzip"), "large guides need compression");
            let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
            z.write_all(body.as_bytes()).unwrap();
            let z = z.finish().unwrap();
            let code = if body.is_empty() { "403 Forbidden" } else { "200 OK" };
            let _ = write!(c, "HTTP/1.1 {code}\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", z.len());
            let _ = c.write_all(&z);
        }
    });
    host
}

type Tv = Harness<'static, Option<App>>;
fn open(size: [f32; 2], tv: bool, sources: &[String]) -> (Tv, Rc<RefCell<Seen>>) {
    let save = serde_json::json!({ "sources": sources.iter().map(|l| serde_json::json!({ "name": "My channels", "list": l })).collect::<Vec<_>>() }).to_string();
    open_saved(size, tv, save)
}
fn open_saved(size: [f32; 2], tv: bool, save: String) -> (Tv, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let s = seen.clone();
    let mut h = Harness::builder().with_size(vec2(size[0], size[1])).wgpu().with_max_steps(8).build_ui_state(
        move |ui, app: &mut Option<App>| match app {
            Some(a) => a.show(ui),
            None => {
                let d = s.clone();
                let phone = Box::new(move |_: &egui::Context, _: &str| Box::new(Desk(d.clone())) as Box<dyn Phone>);
                *app = Some(App::new(ui.ctx(), Some(&save), None, Box::new(Fake(s.clone())), Device { tv, phone: Some(phone), ..Default::default() }));
            }
        },
        None,
    );
    h.run_steps(3);
    let t = std::time::Instant::now();
    while h.state().as_ref().unwrap().loading() {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(3));
        assert!(t.elapsed().as_secs() < 30, "the lists never came");
    }
    h.run_steps(3);
    (h, seen)
}
fn press(h: &mut Tv, keys: &[Key]) {
    for k in keys {
        h.key_press(*k);
        h.run_steps(2);
    }
}
fn shot(h: &mut Tv, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("shots");
    std::fs::create_dir_all(&dir).unwrap();
    h.run_steps(2);
    h.render().unwrap().save(dir.join(format!("{name}.png"))).unwrap();
}
fn app(h: &mut Tv) -> &mut App {
    h.state_mut().as_mut().unwrap()
}

#[test]
fn everything_with_a_remote_control() {
    use Key::*;
    let host = server(600);
    let (mut h, seen) = open([960.0, 540.0], true, &[]);
    h.get_by_label("Code to scan");
    shot(&mut h, "tv_setup");
    // The phone sends the link, and the channels are there.
    seen.borrow_mut().letter = Some(format!("name=From+my+phone&list={}%2Flist", host.replace(':', "%3A").replace('/', "%2F")));
    let t = std::time::Instant::now();
    while app(&mut h).list.is_empty() || app(&mut h).loading() {
        h.run_steps(1);
        std::thread::sleep(std::time::Duration::from_millis(3));
        assert!(t.elapsed().as_secs() < 30);
    }
    h.run_steps(3);
    assert_eq!(app(&mut h).list.len(), 600);
    shot(&mut h, "tv_added");
    press(&mut h, &[Enter]);
    assert!(!app(&mut h).lists, "OK on Watch closes the window");
    press(&mut h, &[ArrowDown, ArrowDown, Enter]);
    assert_eq!(seen.borrow().played, ["http://tv.example/live/me/pw/3.ts"]);
    let small = seen.borrow().place.unwrap();
    assert!(small.width() > 300.0 && small.width() < 500.0);
    shot(&mut h, "tv_small");
    press(&mut h, &[Enter]);
    assert!(app(&mut h).full && seen.borrow().place.unwrap().width() > 940.0);
    press(&mut h, &[ArrowDown]);
    assert_eq!(app(&mut h).playing(), Some(3));
    shot(&mut h, "tv_full");
    press(&mut h, &[Num4, Num2]);
    let t = std::time::Instant::now();
    while app(&mut h).playing() != Some(41) {
        h.run_steps(5);
        assert!(t.elapsed().as_secs() < 20, "numbers choose a channel");
    }
    press(&mut h, &[Escape]);
    assert!(!app(&mut h).full);
    // Groups, then the search with letters on the screen.
    press(&mut h, &[ArrowLeft, ArrowUp, ArrowUp, ArrowUp]);
    assert_eq!(app(&mut h).pane, Pane::Top(0));
    press(&mut h, &[ArrowDown, ArrowLeft, ArrowDown, ArrowDown, ArrowDown]);
    assert_eq!((app(&mut h).group, app(&mut h).shown()), (Group::Of(0), 100));
    press(&mut h, &[ArrowRight, Home, ArrowUp, Enter, ArrowDown, ArrowDown, ArrowDown, Enter, Enter]);
    assert_eq!(app(&mut h).search, "44");
    shot(&mut h, "tv_letters");
    press(&mut h, &[Escape]);
    assert!(app(&mut h).shown() < 20 && app(&mut h).pane == Pane::List);
    // The guide.
    press(&mut h, &[Escape, ArrowUp, ArrowRight, Enter]);
    if !app(&mut h).guide_open {
        press(&mut h, &[Home, ArrowUp, ArrowRight, Enter]);
    }
    assert!(app(&mut h).guide_open);
    press(&mut h, &[ArrowDown, ArrowRight]);
    shot(&mut h, "tv_guide");
    press(&mut h, &[Escape]);
    assert!(!app(&mut h).guide_open);
}

#[test]
fn sleep_and_the_last_channel() {
    use Key::*;
    let host = server(60);
    let (mut h, seen) = open([960.0, 540.0], true, &[format!("{host}/list")]);
    press(&mut h, &[Enter, ArrowDown, Enter, Enter]);
    assert!(app(&mut h).full && app(&mut h).playing() == Some(1));
    // Right goes to the channel before, and back again.
    press(&mut h, &[ArrowRight]);
    assert_eq!(app(&mut h).playing(), Some(0));
    press(&mut h, &[ArrowRight]);
    assert_eq!((app(&mut h).playing(), app(&mut h).at), (Some(1), 1));
    press(&mut h, &[Escape, Home, ArrowUp, ArrowRight, ArrowRight, ArrowRight, ArrowRight, Enter]);
    h.get_by_label("30 min");
    shot(&mut h, "tv_sleep");
    press(&mut h, &[Enter, Enter, Enter]);
    h.get_by_label("120 min");
    press(&mut h, &[Enter]);
    assert!(app(&mut h).sleep.is_none());
    // In the last minute a press only keeps it on.
    press(&mut h, &[Enter, ArrowDown, ArrowRight]);
    assert!(app(&mut h).full);
    let t = h.ctx.input(|i| i.time);
    app(&mut h).sleep = Some(t + 40.0);
    h.run_steps(2);
    shot(&mut h, "tv_dozing");
    press(&mut h, &[ArrowDown]);
    assert_eq!(app(&mut h).playing(), Some(1));
    assert!(app(&mut h).sleep.unwrap() > t + 1700.0);
    // Nobody is there: it goes off.
    app(&mut h).sleep = Some(t);
    h.run_steps(2);
    let a = app(&mut h);
    assert!(a.playing().is_none() && !a.full && a.sleep.is_none());
    assert!(!seen.borrow().on);
}
#[test]
fn start_with_the_last_channel() {
    use Key::*;
    let host = server(60);
    let (mut h, _) = open([960.0, 1000.0], true, &[format!("{host}/list")]);
    press(&mut h, &[ArrowDown, ArrowDown, Enter]);
    let playing = app(&mut h).playing().unwrap();
    // The times of the guide can be moved, and the choice is kept.
    let from = |a: &App| a.on_now(playing).1.unwrap().from;
    let was = from(app(&mut h));
    app(&mut h).full = false;
    app(&mut h).lists = true;
    h.run_steps(3);
    for b in ["Later", "Later", "Starts without a channel"] {
        h.get_by_label(b).click();
        h.run_steps(3);
    }
    h.get_by_label("+1:00 h");
    shot(&mut h, "tv-choices");
    assert!(from(app(&mut h)) != was);
    let save = serde_json::to_string(&app(&mut h).save).unwrap();
    let (mut h, seen) = open_saved([960.0, 540.0], true, save);
    assert_eq!(app(&mut h).playing(), Some(playing));
    assert!(app(&mut h).full && seen.borrow().played.len() == 1);
    // Turned off, nothing plays by itself.
    app(&mut h).save.resume = false;
    let save = serde_json::to_string(&app(&mut h).save).unwrap();
    let (mut h, seen) = open_saved([960.0, 540.0], true, save);
    assert!(app(&mut h).playing().is_none() && seen.borrow().played.is_empty());
}
#[test]
fn a_phone() {
    let host = server(600);
    let (mut h, seen) = open([390.0, 844.0], false, &[format!("{host}/list")]);
    shot(&mut h, "phone_list");
    h.get_by_role_and_label(Role::Button, "News channel 6").click();
    h.run_steps(3);
    assert_eq!(seen.borrow().played.len(), 1);
    assert_eq!(seen.borrow().place.unwrap().height().round(), (seen.borrow().place.unwrap().width() * 9.0 / 16.0).round());
    shot(&mut h, "phone_play");
    h.get_by_role_and_label(Role::Button, "Sport channel 1").click();
    h.run_steps(3);
    h.get_by_label("Last").click();
    h.run_steps(3);
    assert_eq!(app(&mut h).playing(), Some(5));
    assert!(h.ctx.content_rect().contains_rect(h.get_by_label("Sleep").rect()));
    shot(&mut h, "phone_last");
    h.get_by_label("Favourite").click();
    h.run_steps(3);
    assert_eq!(app(&mut h).save.favourites.len(), 1);
    h.get_by_label("Guide").click();
    h.run_steps(3);
    shot(&mut h, "phone_guide");
    h.get_by_label("Guide").click();
    h.run_steps(2);
    h.get_by_label("Lists").click();
    h.run_steps(3);
    shot(&mut h, "phone_lists");
    let inside = h.ctx.content_rect();
    for n in ["Add", "Remove", "Light"] {
        assert!(inside.contains_rect(h.get_by_label(n).rect()), "{n} sticks out");
    }
}

#[test]
fn a_computer() {
    let host = server(600);
    let (mut h, seen) = open([1180.0, 720.0], false, &[format!("{host}/list"), format!("{host}/nothing")]);
    h.get_by_role_and_label(Role::Button, "Sport channel 1").click();
    h.run_steps(3);
    shot(&mut h, "pc");
    app(&mut h).save.light = true;
    h.get_by_label("Guide").click();
    h.run_steps(3);
    shot(&mut h, "pc_guide_light");
    h.get_by_label("Guide").click();
    h.run_steps(3);
    // Nine is off the air in both forms.
    h.get_by_role_and_label(Role::Button, "Children channel 9").click();
    h.run_steps(8);
    let p = seen.borrow().played.clone();
    assert_eq!(p[1..], ["http://tv.example/live/me/pw/9.ts", "http://tv.example/live/me/pw/9.m3u8"]);
    assert_eq!(app(&mut h).playing(), Some(8));
}

#[test]
fn stays_quick_with_a_hundred_thousand_channels() {
    let host = server(100_000);
    let (mut h, _) = open([1180.0, 720.0], false, &[format!("{host}/list")]);
    assert_eq!(app(&mut h).shown(), 100_000);
    let t = std::time::Instant::now();
    for _ in 0..30 {
        press(&mut h, &[Key::PageDown]);
    }
    let step = t.elapsed() / 60;
    println!("{step:?} for a picture");
    assert!(step.as_millis() < 30);
    press(&mut h, &[Key::End]);
    h.get_by_role_and_label(Role::Button, "Music channel 100000");
}

/// With the real player and a real channel: HEXATV_STREAM is the address of a list. Leaves pictures behind.
#[test]
fn a_real_channel() {
    let Ok(list) = std::env::var("HEXATV_STREAM") else { return };
    let mut h = Harness::builder().with_size(vec2(1180.0, 720.0)).wgpu().with_max_steps(8).build_ui_state(
        move |ui, app: &mut Option<App>| match app {
            Some(a) => a.show(ui),
            None => {
                let save = serde_json::json!({ "sources": [{ "name": "Test", "list": list }] }).to_string();
                *app = Some(App::new(ui.ctx(), Some(&save), None, hexatv::player::new(ui.ctx()), Device::default()));
            }
        },
        None,
    );
    let wait = |h: &mut Tv, s: f32| {
        let t = std::time::Instant::now();
        while t.elapsed().as_secs_f32() < s {
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    wait(&mut h, 2.0);
    for i in 0..app(&mut h).list.len() {
        press(&mut h, &[Key::Enter]);
        wait(&mut h, 6.0);
        shot(&mut h, &format!("real_{i}"));
        press(&mut h, &[Key::ArrowDown]);
    }
    // Somebody in a hurry.
    press(&mut h, &[Key::Home, Key::Enter, Key::Enter]);
    for i in 0..40 {
        press(&mut h, &[Key::ArrowDown]);
        wait(&mut h, (i % 5) as f32 * 0.12);
    }
    assert!(app(&mut h).playing().is_some());
}
