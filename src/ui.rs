//! The window: groups, channels, the picture, the guide, and where the channels come from.

use crate::epg::{Guide, Reader, Show, Time};
use crate::fetch::{Load, Piece};
use crate::m3u::{List, other_form};
use crate::player::{Kind, Player, State};
use crate::remote::{steer, unchosen};
use crate::source::{Form, Source};
use chrono::TimeZone;
use eframe::egui::{self, Align2, Button, Color32, Event, FontFamily, FontId, Frame, Id, Key, Margin, Modal, Panel, Pos2, Rect, RichText, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, pos2, vec2};
use hexa_ui::{Palette, TV};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    pub sources: Vec<Source>,
    pub favourites: Vec<String>,
    pub recent: Vec<String>,
    pub volume: f32,
    pub light: bool,
    /// Starts with the channel that was watched last.
    pub resume: bool,
    /// Half hours that the times of the guide are moved by.
    pub offset: i32,
}
impl Default for Save {
    fn default() -> Save {
        Save { sources: vec![], favourites: vec![], recent: vec![], volume: 1.0, light: false, resume: false, offset: 0 }
    }
}

/// What a phone sent, wherever its page runs.
pub trait Phone {
    fn address(&self) -> Result<String, String>;
    fn take(&mut self) -> Option<String>;
}
#[derive(Default)]
pub struct Device {
    pub tv: bool,
    /// Opens the page for phones, with a code. Browsers cannot.
    pub phone: Option<Box<dyn Fn(&egui::Context, &str) -> Box<dyn Phone>>>,
    /// A page from a secure website may not open plain http.
    pub secure: bool,
    /// Channels that a link to this app brought along.
    pub add: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    All,
    Favourites,
    Recent,
    Of(u32),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pane {
    Top(usize),
    Groups,
    List,
}
#[derive(Clone, Copy, PartialEq)]
enum Field {
    Search,
    List,
    Guide,
    Name,
    Server,
    User,
    Password,
}

enum Step {
    /// Number of the source, and the text so far.
    List(usize, Load, Vec<u8>),
    Guide(Load, Option<Reader>),
}

struct Now {
    channel: usize,
    since: f64,
    played: bool,
    /// Tries with the other form of the address, or after a break.
    tries: u32,
    again_at: Option<f64>,
    problem: Option<String>,
}

pub struct App {
    pub save: Save,
    pub list: List,
    pub device: Device,
    pub pane: Pane,
    pub group: Group,
    pub search: String,
    pub full: bool,
    pub guide_open: bool,
    /// The window with the lists.
    pub lists: bool,
    write: Option<Box<dyn Fn(&str)>>,
    player: Box<dyn Player>,
    guides: Vec<Guide>,
    todo: Vec<Source>,
    guide_todo: Vec<String>,
    step: Option<Step>,
    guide_at: Time,
    problems: Vec<String>,
    counts: Vec<usize>,
    group_sizes: Vec<u32>,
    shown: Vec<u32>,
    stale: bool,
    favourites: HashSet<String>,
    pub at: usize,
    group_at: usize,
    /// The list goes to the selected row.
    reveal: bool,
    now: Option<Now>,
    banner: f64,
    digits: String,
    digits_at: f64,
    hole: Rect,
    /// How far the guide is moved, in half hours.
    shift: i64,
    form: Form,
    login: bool,
    typing: Option<(Field, usize, usize)>,
    phone: Option<Box<dyn Phone>>,
    qr: Option<(String, qrcodegen::QrCode)>,
    message: Option<Result<String, String>>,
    /// When the channel is turned off by itself.
    pub sleep: Option<f64>,
    reached: Option<Id>,
    can_back: bool,
    /// Nothing was watched since the start.
    fresh: bool,
}

const LETTERS: [&str; 6] = ["abcdefghij", "klmnopqrst", "uvwxyz0123", "456789.:/-", "_?=&@%+~#,", "⌫ "];
const GUIDE_AGE: Time = 12 * 3600;

fn clock(t: Time) -> String {
    chrono::Local.timestamp_opt(t as i64, 0).single().map_or(String::new(), |t| t.format("%H:%M").to_string())
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(hexa_ui::BOLD.into()))
}
/// One line of text, cut off where the room ends.
fn line(p: &egui::Painter, at: Pos2, text: &str, font: FontId, color: Color32, width: f32) {
    let mut j = egui::text::LayoutJob::simple_singleline(text.replace('\n', " "), font, color);
    j.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    let g = p.layout_job(j);
    p.galley(pos2(at.x, at.y - g.size().y / 2.0), g, color);
}
fn star(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    let at = |i: usize, r: f32| c + egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 10.0 - std::f32::consts::FRAC_PI_2) * r;
    for i in (0..10).step_by(2) {
        p.add(Shape::convex_polygon(vec![at(i, r), at(i + 1, r * 0.45), c, at(i + 9, r * 0.45)], color, Stroke::NONE));
    }
}

impl App {
    pub fn new(ctx: &egui::Context, saved: Option<&str>, write: Option<Box<dyn Fn(&str)>>, player: Box<dyn Player>, mut device: Device) -> App {
        ctx.set_fonts(hexa_ui::fonts());
        hexa_ui::install(ctx, &TV);
        let mut save: Save = saved.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        let mut message = None;
        if let Some(a) = device.add.take() {
            message = Some(Form::from_page(&a).source().map(|s| {
                let text = format!("{} was added.", s.name);
                save.sources.retain(|o| o.list != s.list);
                save.sources.push(s);
                text
            }));
        }
        let lists = save.sources.is_empty() || message.is_some();
        let mut app = App {
            favourites: save.favourites.iter().cloned().collect(),
            save,
            list: List::default(),
            device,
            pane: Pane::List,
            group: Group::All,
            search: String::new(),
            full: false,
            guide_open: false,
            lists,
            write,
            player,
            guides: vec![],
            todo: vec![],
            guide_todo: vec![],
            step: None,
            guide_at: 0,
            problems: vec![],
            counts: vec![],
            group_sizes: vec![],
            shown: vec![],
            stale: true,
            at: 0,
            group_at: 0,
            reveal: false,
            now: None,
            banner: 0.0,
            digits: String::new(),
            digits_at: 0.0,
            hole: Rect::NOTHING,
            shift: 0,
            form: Form::default(),
            login: false,
            typing: None,
            phone: None,
            qr: None,
            message,
            sleep: None,
            reached: None,
            can_back: false,
            fresh: true,
        };
        app.player.volume(app.save.volume);
        app.reload();
        app.store();
        app
    }
    fn store(&self) {
        if let (Some(w), Ok(t)) = (&self.write, serde_json::to_string(&self.save)) {
            w(&t);
        }
    }

    // Loading ---------------------------------------------------------------------------------

    /// Reads all lists again.
    pub fn reload(&mut self) {
        self.list = List::default();
        (self.guides, self.guide_todo, self.problems, self.counts, self.group_sizes) = Default::default();
        self.step = None;
        self.todo = self.save.sources.clone();
        self.todo.reverse();
        self.stale = true;
        self.now = None;
        self.player.stop();
    }
    pub fn loading(&self) -> bool {
        self.step.is_some() || !self.todo.is_empty() || !self.guide_todo.is_empty()
    }
    /// Goes on with the downloads, for a moment only: the window stays quick while a large guide is read.
    fn load(&mut self, ctx: &egui::Context) {
        let start = web_now();
        while web_now() - start < 0.008 {
            let c = ctx.clone();
            let wake = move || c.request_repaint();
            match self.step.take() {
                None => {
                    if let Some(s) = self.todo.pop() {
                        self.step = Some(Step::List(self.counts.len(), Load::start(&s.list, wake), vec![]));
                    } else if let Some(g) = self.guide_todo.pop() {
                        self.step = Some(Step::Guide(Load::start(&g, wake), Some(Reader::new(&self.list, crate::now()))));
                    } else {
                        // The guide runs out while the TV stays on.
                        if self.guide_at > 0 && crate::now() > self.guide_at + GUIDE_AGE {
                            self.ask_guides();
                            continue;
                        }
                        return;
                    }
                }
                Some(Step::List(i, mut l, mut text)) => match l.take() {
                    None => {
                        self.step = Some(Step::List(i, l, text));
                        break;
                    }
                    Some(Piece::Data(d)) if text.len() < 400 << 20 => {
                        text.extend(d);
                        self.step = Some(Step::List(i, l, text));
                    }
                    Some(Piece::Data(_)) => self.listed(i, Err("This list is too large.".into())),
                    Some(Piece::Failed(e)) => self.listed(i, Err(e)),
                    Some(Piece::Done) => {
                        // Lists that are files are often zipped.
                        if text.starts_with(&[0x1f, 0x8b]) {
                            let mut t = vec![];
                            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::MultiGzDecoder::new(&text[..]), 400 << 20), &mut t);
                            text = t;
                        }
                        let n = self.list.add(&String::from_utf8_lossy(&text));
                        self.listed(i, if n > 0 { Ok(n) } else { Err("There are no channels in it. Is it the link to an M3U list?".into()) });
                    }
                },
                Some(Step::Guide(mut l, mut r)) => match l.take() {
                    None => {
                        self.step = Some(Step::Guide(l, r));
                        break;
                    }
                    Some(Piece::Data(d)) => {
                        let fed = r.as_mut().map_or(Ok(()), |r| r.feed(&d));
                        match fed {
                            Ok(()) => self.step = Some(Step::Guide(l, r)),
                            Err(e) => self.problems.push(e),
                        }
                    }
                    Some(Piece::Failed(e)) => self.problems.push(format!("The guide: {e}")),
                    Some(Piece::Done) => match r.take().map(Reader::finish) {
                        Some(Ok(mut g)) => {
                            g.shift(self.save.offset as i64 * 1800);
                            if g.known() == 0 {
                                self.problems.push("The guide has nothing for these channels.".into());
                            }
                            self.guides.push(g);
                        }
                        Some(Err(e)) => self.problems.push(e),
                        None => {}
                    },
                },
            }
        }
        // In browsers nothing calls when a piece arrives.
        ctx.request_repaint_after_secs(if cfg!(target_arch = "wasm32") { 0.03 } else { 0.5 });
    }
    fn listed(&mut self, i: usize, r: Result<usize, String>) {
        self.counts.push(*r.as_ref().unwrap_or(&0));
        if let Err(e) = r {
            self.problems.push(format!("{}: {e}", self.save.sources.get(i).map_or("", |s| &s.name)));
        }
        self.stale = true;
        self.group_sizes = vec![0; self.list.groups.len()];
        self.list.channels.iter().for_each(|c| self.group_sizes[c.group as usize] += 1);
        // The guides come after all lists, because they are read for the channels there are.
        if self.todo.is_empty() {
            self.ask_guides();
        }
    }
    fn ask_guides(&mut self) {
        self.guides.clear();
        self.guide_at = crate::now();
        let mut all: Vec<String> = self.save.sources.iter().map(|s| s.guide.clone()).filter(|g| !g.is_empty()).collect();
        // A guide of one's own goes before the one the list names.
        if all.is_empty() {
            all.extend(self.list.guide.clone());
        }
        all.reverse();
        self.guide_todo = all;
    }

    // Channels --------------------------------------------------------------------------------

    fn key(&self, i: usize) -> String {
        format!("{}\n{}", self.list.name(i), self.list.id(i))
    }
    /// Fills the list on the screen.
    fn choose(&mut self) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let was = self.shown.get(self.at).copied();
        let small = self.search.to_lowercase();
        let words: Vec<&str> = small.split_whitespace().collect();
        let all = 0..self.list.len() as u32;
        self.shown = if !words.is_empty() {
            all.filter(|i| self.list.has(*i as usize, &words)).collect()
        } else {
            match self.group {
                Group::All => all.collect(),
                Group::Of(g) => all.filter(|i| self.list.channels[*i as usize].group == g).collect(),
                Group::Favourites if self.favourites.is_empty() => vec![],
                Group::Favourites => all.filter(|i| self.favourites.contains(&self.key(*i as usize))).collect(),
                Group::Recent => {
                    let want: std::collections::HashMap<&str, usize> = self.save.recent.iter().enumerate().map(|(i, r)| (r.as_str(), i)).collect();
                    let mut v: Vec<(usize, u32)> = if want.is_empty() { vec![] } else { all.filter_map(|i| Some((*want.get(self.key(i as usize).as_str())?, i))).collect() };
                    v.sort();
                    v.dedup_by_key(|v| v.0);
                    v.into_iter().map(|v| v.1).collect()
                }
            }
        };
        self.at = was.and_then(|w| self.shown.iter().position(|s| *s == w)).unwrap_or(0);
        self.reveal = true;
    }
    pub fn shown(&self) -> usize {
        self.shown.len()
    }
    fn group_list(&self) -> Vec<Group> {
        [Group::All, Group::Favourites, Group::Recent].into_iter().chain((0..self.list.groups.len() as u32).map(Group::Of)).collect()
    }
    fn group_name(&self, g: Group) -> &str {
        match g {
            Group::All => "All channels",
            Group::Favourites => "Favourites",
            Group::Recent => "Watched lately",
            Group::Of(i) => &self.list.groups[i as usize],
        }
    }
    fn open_group(&mut self, i: usize) {
        self.group_at = i;
        self.group = self.group_list()[i];
        self.search.clear();
        self.at = 0;
        self.shown.clear();
        self.stale = true;
    }
    fn favourite(&mut self, i: usize) {
        let k = self.key(i);
        if self.favourites.remove(&k) {
            self.save.favourites.retain(|f| *f != k);
        } else {
            self.save.favourites.push(k.clone());
            self.favourites.insert(k);
        }
        self.stale = self.group == Group::Favourites;
        self.store();
    }
    /// The channel that the star button is about.
    fn meant(&self) -> Option<usize> {
        if self.full || matches!(self.pane, Pane::Top(_)) { self.now.as_ref().map(|n| n.channel) } else { None }.or(self.shown.get(self.at).map(|i| *i as usize))
    }
    pub fn play(&mut self, channel: usize, t: f64) {
        let (url, agent) = (self.list.url(channel).to_string(), self.list.agent(channel).to_string());
        self.now = Some(Now { channel, since: t, played: false, tries: 0, again_at: None, problem: None });
        self.banner = t + 5.0;
        if self.device.secure && url.starts_with("http:") {
            self.player.stop();
            self.now.as_mut().unwrap().problem = Some("Browsers do not let a secure website open this channel (http). Use the HexaTV app for it.".into());
            return;
        }
        self.player.play(&url, &agent);
        let k = self.key(channel);
        self.save.recent.retain(|r| *r != k);
        self.save.recent.insert(0, k);
        self.save.recent.truncate(50);
        self.store();
    }
    pub fn playing(&self) -> Option<usize> {
        self.now.as_ref().map(|n| n.channel)
    }
    /// Goes on with the last channel, once the lists are there.
    fn resume(&mut self, ctx: &egui::Context, t: f64) {
        if !self.fresh || self.counts.len() < self.save.sources.len() {
            return;
        }
        self.fresh = false;
        if self.save.resume && !self.lists && self.now.is_none() {
            self.last(t);
            if self.device.tv && self.now.is_some() {
                self.set_full(ctx, true, t);
            }
        }
    }
    /// The channel before this one. Used again, it goes back.
    fn last(&mut self, t: f64) {
        let Some(k) = self.save.recent.get(self.now.is_some() as usize).cloned() else { return };
        let Some(c) = (0..self.list.len()).find(|i| self.key(*i) == k) else { return };
        if let Some(i) = self.shown.iter().position(|s| *s as usize == c) {
            self.at = i;
            self.reveal = true;
        }
        self.play(c, t);
    }
    /// Off, 30, 60, 90 and 120 minutes, one after the other.
    fn next_sleep(&mut self, t: f64) {
        let half = self.sleep.map_or(0, |s| ((s - t) / 1800.0).ceil().max(0.0) as u32);
        self.sleep = (half < 4).then(|| t + (half + 1) as f64 * 1800.0);
    }
    /// Turns the channel off when it is time. In the last minute, any key or touch keeps it on.
    fn doze(&mut self, ctx: &egui::Context, t: f64) {
        let Some(s) = self.sleep else { return };
        if self.now.is_none() && s <= t {
            self.sleep = None;
        } else if s <= t {
            self.sleep = None;
            self.set_full(ctx, false, t);
            self.stop();
        } else if s - t <= 60.0 && self.now.is_some() {
            let awake = ctx.input_mut(|i| {
                let n = i.events.len();
                i.events.retain(|e| !matches!(e, Event::Key { pressed: true, .. }));
                n != i.events.len() || i.pointer.any_pressed()
            });
            if awake {
                self.sleep = Some(t + 1800.0);
            } else {
                ctx.request_repaint_after_secs(1.0);
            }
        } else {
            ctx.request_repaint_after_secs((s - t - 60.0).max(0.0) as f32 + 0.01);
        }
    }
    fn stop(&mut self) {
        self.now = None;
        self.player.stop();
        self.full = false;
    }
    /// Up and down through the list.
    fn zap(&mut self, by: isize, t: f64) {
        if self.shown.is_empty() {
            return;
        }
        let here = self.now.as_ref().and_then(|n| self.shown.iter().position(|s| *s as usize == n.channel)).unwrap_or(self.at);
        self.at = (here as isize + by).rem_euclid(self.shown.len() as isize) as usize;
        self.reveal = true;
        self.play(self.shown[self.at] as usize, t);
    }
    /// Looks after the channel that is on: another form of the address, and new tries after a break.
    fn watch(&mut self, ctx: &egui::Context, t: f64) {
        let Some(n) = &mut self.now else { return };
        if n.problem.is_some() {
            return;
        }
        if let Some(a) = n.again_at {
            if t < a {
                ctx.request_repaint_after_secs((a - t) as f32 + 0.01);
                return;
            }
            n.again_at = None;
            n.since = t;
            let (url, agent) = (self.list.url(n.channel).to_string(), self.list.agent(n.channel).to_string());
            // The form that worked before is the first to be tried again.
            let url = if n.tries % 2 == 1 { other_form(&url).unwrap_or(url) } else { url };
            self.player.play(&url, &agent);
            return;
        }
        let mut s = self.player.state();
        if s == State::Loading {
            if t - n.since > 25.0 {
                s = State::Failed("It does not answer.".into());
            } else {
                ctx.request_repaint_after_secs(0.2);
            }
        }
        match s {
            State::Playing => {
                n.played = true;
                if t - n.since > 60.0 {
                    n.tries &= 1;
                }
                ctx.request_repaint_after_secs(1.0);
            }
            State::Failed(why) => {
                let other = other_form(self.list.url(n.channel)).is_some() && self.player.kind() != Kind::Outside;
                let most = if n.played { 5 } else if other { 1 } else { 0 };
                if n.tries < most {
                    n.tries += if n.played && !other { 2 } else { 1 };
                    n.again_at = Some(if n.played { t + 1.5 } else { t });
                    ctx.request_repaint();
                } else {
                    n.problem = Some(why);
                    self.player.stop();
                }
            }
            // Its own window was closed.
            State::Idle => self.now = None,
            State::Loading => {}
        }
    }
    pub fn on_now(&self, channel: usize) -> (Option<&Show>, Option<&Show>) {
        let t = crate::now();
        self.guides.iter().map(|g| g.now(channel, t)).find(|n| n.0.is_some() || n.1.is_some()).unwrap_or((None, None))
    }
    fn shows(&self, channel: usize) -> &[Show] {
        self.guides.iter().map(|g| g.shows(channel)).find(|s| !s.is_empty()).unwrap_or(&[])
    }

    // Keys ------------------------------------------------------------------------------------

    fn set_full(&mut self, ctx: &egui::Context, on: bool, t: f64) {
        self.full = on && self.now.is_some() && self.player.kind() != Kind::Outside;
        self.banner = t + 4.0;
        if !self.device.tv {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.full));
        }
    }
    fn keys(&mut self, ui: &Ui, t: f64) {
        let ctx = ui.ctx().clone();
        if self.lists || self.typing.is_some() || ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        let writing = ctx.text_edit_focused();
        let mut pressed = vec![];
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Key { key, pressed: true, modifiers, .. } if !modifiers.any() && (!writing || matches!(key, Key::ArrowDown | Key::ArrowUp | Key::Enter | Key::Escape)) => {
                    pressed.push(*key);
                    // The keyboard of the system still needs to know that writing ended.
                    writing && *key == Key::Escape
                }
                _ => true,
            });
        });
        for k in pressed {
            if writing {
                ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
                self.pane = Pane::List;
                if k == Key::Enter {
                    self.enter(&ctx, t);
                }
                continue;
            }
            let digit = Key::ALL.iter().position(|a| *a == k).zip(Key::ALL.iter().position(|a| *a == Key::Num0)).and_then(|(a, z)| a.checked_sub(z)).filter(|d| *d < 10);
            if let Some(d) = digit {
                if self.digits.len() < 6 {
                    self.digits.push((b'0' + d as u8) as char);
                }
                self.digits_at = t + 1.6;
                continue;
            }
            match k {
                Key::M => self.set_volume(if self.save.volume > 0.0 { 0.0 } else { 1.0 }),
                Key::Plus | Key::Equals => self.set_volume(self.save.volume + 0.1),
                Key::Minus => self.set_volume(self.save.volume - 0.1),
                Key::L | Key::Backspace => self.last(t),
                Key::F | Key::F11 => self.set_full(&ctx, !self.full, t),
                Key::S => {
                    if let Some(c) = self.meant() {
                        self.favourite(c);
                    }
                }
                _ if self.full => match k {
                    Key::ArrowUp | Key::PageUp => self.zap(-1, t),
                    Key::ArrowDown | Key::PageDown => self.zap(1, t),
                    Key::Enter | Key::Space => {
                        if self.now.as_ref().is_some_and(|n| n.problem.is_some()) {
                            self.play(self.now.as_ref().unwrap().channel, t);
                        } else {
                            self.banner = if self.banner > t { t } else { t + 8.0 };
                        }
                    }
                    Key::ArrowRight => self.last(t),
                    Key::Escape | Key::ArrowLeft => self.set_full(&ctx, false, t),
                    _ => {}
                },
                _ => self.key_in_list(&ctx, k, t),
            }
        }
        if !self.digits.is_empty() {
            if t >= self.digits_at {
                let n = std::mem::take(&mut self.digits).parse::<usize>().unwrap_or(0);
                if n > 0 && n <= self.shown.len() {
                    self.at = n - 1;
                    self.reveal = true;
                    self.play(self.shown[self.at] as usize, t);
                }
            } else {
                ctx.request_repaint_after_secs((self.digits_at - t) as f32 + 0.01);
            }
        }
    }
    fn key_in_list(&mut self, ctx: &egui::Context, k: Key, t: f64) {
        let page = 8;
        let wide = !hexa_ui::narrow(ctx) && !self.guide_open;
        match (self.pane, k) {
            (Pane::Top(i), Key::ArrowLeft) => self.pane = Pane::Top(i.saturating_sub(1)),
            (Pane::Top(i), Key::ArrowRight) => self.pane = Pane::Top((i + 1).min(4)),
            (Pane::Top(_), Key::ArrowDown | Key::Escape) => self.pane = Pane::List,
            (Pane::Top(i), Key::Enter | Key::Space) => self.top(ctx, i),
            (Pane::Groups, Key::ArrowUp) if self.group_at == 0 => self.pane = Pane::Top(0),
            (Pane::Groups, Key::ArrowUp) => self.open_group(self.group_at - 1),
            (Pane::Groups, Key::ArrowDown) => self.open_group((self.group_at + 1).min(self.list.groups.len() + 2)),
            (Pane::Groups, Key::PageUp) => self.open_group(self.group_at.saturating_sub(page)),
            (Pane::Groups, Key::PageDown) => self.open_group((self.group_at + page).min(self.list.groups.len() + 2)),
            (Pane::Groups, Key::ArrowRight | Key::Enter | Key::Escape) => self.pane = Pane::List,
            (Pane::List, Key::ArrowUp) if self.at == 0 => self.pane = Pane::Top(0),
            (Pane::List, Key::ArrowUp) => self.go(self.at - 1),
            (Pane::List, Key::ArrowDown) => self.go(self.at + 1),
            (Pane::List, Key::PageUp) => self.go(self.at.saturating_sub(page)),
            (Pane::List, Key::PageDown) => self.go(self.at + page),
            (Pane::List, Key::Home) => self.go(0),
            (Pane::List, Key::End) => self.go(usize::MAX),
            (Pane::List, Key::ArrowLeft) if self.guide_open => self.shift = (self.shift - 1).max(-4),
            (Pane::List, Key::ArrowRight) if self.guide_open => self.shift = (self.shift + 1).min(92),
            (Pane::List, Key::Escape) if self.guide_open => self.guide_open = false,
            (Pane::List, Key::ArrowLeft) if wide => self.pane = Pane::Groups,
            (Pane::List, Key::ArrowRight) => self.set_full(ctx, true, t),
            (Pane::List, Key::Enter) => self.enter(ctx, t),
            (Pane::List, Key::Escape) if !self.search.is_empty() => {
                self.search.clear();
                self.stale = true;
            }
            _ => {}
        }
    }
    fn go(&mut self, to: usize) {
        self.at = to.min(self.shown.len().saturating_sub(1));
        self.reveal = true;
    }
    /// The first press starts a channel, the second one makes it large.
    fn enter(&mut self, ctx: &egui::Context, t: f64) {
        self.choose();
        let Some(c) = self.shown.get(self.at).map(|c| *c as usize) else { return };
        match &self.now {
            Some(n) if n.channel == c && n.problem.is_none() => self.set_full(ctx, true, t),
            _ => self.play(c, t),
        }
    }
    fn set_volume(&mut self, v: f32) {
        self.save.volume = v.clamp(0.0, 1.0);
        self.player.volume(self.save.volume);
        self.store();
    }
    fn top(&mut self, ctx: &egui::Context, i: usize) {
        match i {
            0 if self.device.tv => self.typing = Some((Field::Search, 0, 0)),
            0 => ctx.memory_mut(|m| m.request_focus(Id::unique("search"))),
            1 => {
                self.guide_open = !self.guide_open;
                self.shift = 0;
                self.pane = Pane::List;
                self.reveal = true;
            }
            2 => {
                if let Some(c) = self.meant() {
                    self.favourite(c);
                }
            }
            3 => self.lists = true,
            _ => {
                let t = ctx.input(|i| i.time);
                self.next_sleep(t);
            }
        }
    }

    // The window ------------------------------------------------------------------------------

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let t = ctx.input(|i| i.time);
        let chosen = ctx.memory(|m| m.focused());
        let moving = !crate::motion::reduced();
        if (ctx.global_style().animation_time > 0.0) != moving {
            hexa_ui::motion(&ctx, moving);
        }
        ctx.set_theme(if self.save.light { egui::ThemePreference::Light } else { egui::ThemePreference::Dark });
        hexa_ui::follow_touch(&ctx);
        if self.device.tv {
            hexa_ui::touch(&ctx, true);
        }
        let p = Palette::new(&TV, ctx.global_style().visuals.dark_mode);
        // The picture may be behind the window. Everything around it is painted, once it is known where it is.
        let back = ui.painter().add(Shape::Noop);
        self.hole = Rect::NOTHING;

        self.load(&ctx);
        self.doze(&ctx, t);
        self.keys(ui, t);
        self.choose();
        self.resume(&ctx, t);
        self.watch(&ctx, t);
        if self.full && self.now.is_none() {
            self.set_full(&ctx, false, t);
        }

        let more = if self.device.tv { 14 } else { 0 };
        if self.full {
            self.picture(ui, ui.max_rect(), t);
            self.over(ui, &p, t);
        } else {
            hexa_ui::strip(ui, &TV);
            let bar = Frame::new().inner_margin(Margin::symmetric(10 + more, 6 + more / 2));
            Panel::top("bar").frame(bar).resizable(false).show_separator_line(false).show(ui, |ui| self.bar(ui, &p));
            let inside = Frame::new().inner_margin(Margin { left: 10 + more, right: 10 + more, top: 0, bottom: more });
            let r = egui::CentralPanel::default().frame(inside).show(ui, |ui| ui.max_rect()).inner;
            if self.guide_open {
                self.timetable(ui, &p, r, t);
            } else if hexa_ui::narrow(&ctx) {
                let mut rest = r;
                if self.now.is_some() {
                    let h = r.width() * 9.0 / 16.0;
                    let v = Rect::from_min_size(r.min, vec2(r.width(), h));
                    self.picture(ui, v, t);
                    rest.min.y = self.about(ui, &p, Rect::from_min_max(pos2(r.left(), v.bottom() + 4.0), r.max), true) + 6.0;
                }
                let g = Rect::from_min_size(rest.min, vec2(rest.width(), 36.0));
                self.group_menu(ui, g);
                rest.min.y += 42.0;
                self.channels(ui, &p, rest, t);
            } else {
                let side = (r.width() * 0.2).clamp(140.0, 230.0);
                let large = (r.width() * 0.42).clamp(220.0, 900.0);
                self.groups(ui, &p, Rect::from_min_size(r.min, vec2(side, r.height())));
                self.channels(ui, &p, Rect::from_min_max(pos2(r.left() + side + 10.0, r.top()), pos2(r.right() - large - 12.0, r.bottom())), t);
                let v = Rect::from_min_size(pos2(r.right() - large, r.top()), vec2(large, large * 9.0 / 16.0));
                self.picture(ui, v, t);
                self.about(ui, &p, Rect::from_min_max(pos2(v.left(), v.bottom() + 8.0), r.max), false);
            }
        }
        if self.lists && !self.full {
            self.lists_window(ui, &p);
        } else {
            self.phone = None;
        }
        if self.typing.is_some() {
            self.letters(ui, &p);
        }
        if !self.digits.is_empty() {
            let c = ctx.content_rect();
            let q = Rect::from_min_size(pos2(c.right() - 170.0, c.top() + 24.0), vec2(140.0, 60.0));
            let top = ctx.debug_painter();
            top.rect_filled(q, 10.0, p.window);
            top.text(q.center(), Align2::CENTER_CENTER, &self.digits, bold(34.0), p.text);
        }

        if let Some(s) = self.sleep.filter(|s| s - t <= 60.0 && self.now.is_some()) {
            let top = ctx.debug_painter();
            let text = format!("Turns off in {} s\n{}", (s - t).ceil().max(0.0), if self.device.tv { "Press any button to keep watching" } else { "Press a key or touch to keep watching" });
            let g = top.layout(text, FontId::proportional(18.0), p.text, ctx.content_rect().width() - 60.0);
            let q = Rect::from_center_size(pos2(ctx.content_rect().center().x, ctx.content_rect().top() + 70.0), g.size() + vec2(36.0, 24.0));
            top.rect_filled(q, 10.0, p.window);
            top.galley(q.min + vec2(18.0, 12.0), g, p.text);
        }

        // A window over the picture: behind the window it would still be seen, so it stays.
        let points = ctx.pixels_per_point();
        self.player.place(self.hole, points);
        let whole = ctx.content_rect().expand(2.0);
        let hole = self.hole;
        let bg = if self.player.kind() == Kind::Behind && hole.is_positive() {
            [Rect::from_min_max(whole.min, pos2(whole.right(), hole.top())), Rect::from_min_max(pos2(whole.left(), hole.bottom()), whole.max), Rect::from_min_max(pos2(whole.left(), hole.top()), hole.left_bottom()), Rect::from_min_max(hole.right_top(), pos2(whole.right(), hole.bottom()))].into_iter().map(|r| Shape::rect_filled(r, 0.0, p.bg)).collect()
        } else {
            vec![Shape::rect_filled(whole, 0.0, p.bg)]
        };
        ui.painter().set(back, Shape::Vec(bg));

        self.reached = if self.lists && self.typing.is_none() { steer(&ctx, chosen) } else { None };
        if self.device.tv && self.lists && let Some(f) = ctx.memory(|m| m.focused()) && let Some(r) = ctx.read_response(f).filter(|r| r.interact_rect.is_positive()) {
            ctx.debug_painter().rect_stroke(r.rect.expand(3.0), 8.0, Stroke::new(3.0, p.accent), StrokeKind::Outside);
        }
        let can = self.full || self.guide_open || self.lists && !self.list.is_empty() || self.typing.is_some() || !self.search.is_empty() || matches!(self.pane, Pane::Top(_));
        if can != self.can_back {
            self.can_back = can;
            #[cfg(target_arch = "wasm32")]
            crate::web::can_back(can);
        }
        // The clock and the bars of what is on.
        ctx.request_repaint_after_secs(20.0);
    }

    fn bar(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let phone = hexa_ui::narrow(&ctx);
        let high = if self.device.tv || hexa_ui::touched(&ctx) { 36.0 } else { 28.0 };
        ui.horizontal(|ui| {
            if !phone {
                ui.label(RichText::new("HexaTV").font(bold(18.0)));
                ui.add_space(12.0);
            }
            let ring = |ui: &Ui, r: Rect, on: bool| {
                if on {
                    ui.painter().rect_stroke(r.expand(1.0), 6.0, Stroke::new(3.0, p.accent), StrokeKind::Outside);
                }
            };
            let sel = |i: usize| self.pane == Pane::Top(i) && !self.lists;
            let marks = [sel(0), sel(1), sel(2), sel(3), sel(4)];
            let w = if phone { (ui.available_width() - 284.0).max(80.0) } else { 240.0 };
            if self.device.tv {
                let t = if self.search.is_empty() { RichText::new("Search").weak() } else { RichText::new(self.search.as_str()) };
                let r = ui.add_sized([w, high], Button::new(t).sense(Sense::CLICK));
                ring(ui, r.rect, marks[0]);
                if r.clicked() {
                    self.top(&ctx, 0);
                }
            } else {
                let r = ui.add_sized([w, high], TextEdit::singleline(&mut self.search).id(Id::unique("search")).hint_text(if phone { "Search" } else { "Search channels" }).background_color(p.raised).align(Align2::LEFT_CENTER));
                ring(ui, r.rect, marks[0]);
                if r.changed() {
                    self.stale = true;
                    self.shown.clear();
                }
            }
            let mut hit = None;
            let r = ui.add_sized([62.0, high], Button::selectable(self.guide_open, "Guide").frame_when_inactive(true).sense(Sense::CLICK));
            ring(ui, r.rect, marks[1]);
            if r.clicked() {
                hit = Some(1);
            }
            let fav = self.meant().is_some_and(|c| self.favourites.contains(&self.key(c)));
            let r = ui.add_sized([44.0, high], Button::new("").sense(Sense::CLICK)).on_hover_text("Favourite (S)");
            r.widget_info(|| WidgetInfo::selected(Role::Button, true, fav, "Favourite"));
            star(ui.painter(), r.rect.center(), 9.0, if fav { p.accent } else { p.dim });
            ring(ui, r.rect, marks[2]);
            if r.clicked() {
                hit = Some(2);
            }
            let r = ui.add_sized([62.0, high], Button::new("Lists").sense(Sense::CLICK));
            ring(ui, r.rect, marks[3]);
            if r.clicked() {
                hit = Some(3);
            }
            let now = ctx.input(|i| i.time);
            let text = self.sleep.map_or("Sleep".into(), |s| format!("{} min", ((s - now) / 60.0).ceil().max(0.0)));
            let r = ui.add_sized([62.0, high], Button::selectable(self.sleep.is_some(), text).frame_when_inactive(true).sense(Sense::CLICK)).on_hover_text("Turns the channel off after 30, 60, 90 or 120 minutes");
            ring(ui, r.rect, marks[4]);
            if r.clicked() {
                hit = Some(4);
            }
            if let Some(i) = hit {
                self.top(&ctx, i);
            }
            if !phone {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(clock(crate::now())).font(bold(16.0)));
                    let what = match &self.step {
                        Some(Step::List(_, _, b)) => format!("Loading channels… {:.1} MB", b.len() as f32 / 1e6),
                        Some(Step::Guide(..)) => "Loading the guide…".into(),
                        None => self.problems.first().cloned().unwrap_or_default(),
                    };
                    ui.add(egui::Label::new(RichText::new(what).color(p.dim)).truncate());
                });
            }
        });
    }
    fn group_menu(&mut self, ui: &mut Ui, r: Rect) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r));
        let all = self.group_list();
        let mut to = None;
        let name = if self.search.is_empty() { self.group_name(self.group).to_string() } else { "Search".into() };
        let menu = egui::ComboBox::from_id_salt("groups").width(r.width() - 8.0).selected_text(name).height(420.0).show_ui(&mut ui, |ui| {
            ScrollArea::vertical().max_height(400.0).show_rows(ui, 30.0, all.len(), |ui, rows| {
                for i in rows {
                    if ui.add_sized([ui.available_width(), 30.0], Button::selectable(self.group == all[i], self.group_name(all[i])).truncate()).clicked() {
                        to = Some(i);
                    }
                }
            });
        });
        menu.response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, "Group"));
        if let Some(i) = to {
            self.open_group(i);
        }
    }
    fn groups(&mut self, ui: &mut Ui, p: &Palette, r: Rect) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("groups"));
        ui.set_clip_rect(r);
        ui.spacing_mut().item_spacing.y = 2.0;
        let high = if self.device.tv || hexa_ui::touched(ui.ctx()) { 38.0 } else { 28.0 };
        let all = self.group_list();
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if self.pane == Pane::Groups {
            area = area.vertical_scroll_offset(middle(self.group_at, high + 2.0, r.height(), all.len()));
        }
        let mut to = None;
        area.show_rows(&mut ui, high, all.len(), |ui, rows| {
            for i in rows {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, high), Sense::CLICK);
                let name = self.group_name(all[i]);
                let on = self.group == all[i] && self.search.is_empty();
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                self.row(ui, p, r, on, on && self.pane == Pane::Groups, resp.hovered());
                let n = match all[i] {
                    Group::All => self.list.len(),
                    Group::Favourites => self.favourites.len(),
                    Group::Recent => 0,
                    Group::Of(g) => self.group_sizes.get(g as usize).map_or(0, |n| *n as usize),
                };
                let n = if n > 0 { n.to_string() } else { String::new() };
                let w = ui.painter().text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, n, FontId::proportional(11.5), p.dim).width();
                line(ui.painter(), r.left_center() + vec2(10.0, 0.0), name, FontId::proportional(13.5), p.text, r.width() - w - 26.0);
                if resp.clicked() {
                    to = Some(i);
                }
            }
        });
        if let Some(i) = to {
            self.open_group(i);
            self.pane = Pane::List;
        }
    }
    fn row(&self, ui: &Ui, p: &Palette, r: Rect, on: bool, here: bool, hover: bool) {
        if on || hover {
            ui.painter().rect_filled(r, 6.0, if on { p.select } else { p.raised });
        }
        if here && !self.lists {
            ui.painter().rect_stroke(r.shrink(1.5), 6.0, Stroke::new(2.5, p.accent), StrokeKind::Inside);
        }
    }
    fn channels(&mut self, ui: &mut Ui, p: &Palette, r: Rect, t: f64) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("channels"));
        ui.set_clip_rect(r);
        ui.spacing_mut().item_spacing.y = 2.0;
        if self.shown.is_empty() {
            let text = if self.loading() && self.list.is_empty() {
                "Loading channels…"
            } else if !self.search.is_empty() {
                "No channel has this name."
            } else if self.group == Group::Favourites {
                "Choose a channel, then press the star."
            } else if let Some(e) = self.problems.first() {
                e
            } else if self.save.sources.is_empty() {
                "Press Lists to add channels."
            } else {
                "There is nothing here."
            };
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(text).color(p.dim).size(15.0)));
            return;
        }
        let high = if self.device.tv || hexa_ui::touched(ui.ctx()) { 52.0 } else { 44.0 };
        let mut area = ScrollArea::vertical().auto_shrink(false);
        // On a TV the selected row stays in the middle, so there is no waiting for the list to move.
        if std::mem::take(&mut self.reveal) {
            area = area.vertical_scroll_offset(middle(self.at, high + 2.0, r.height(), self.shown.len()));
        }
        let mut hit = None;
        area.show_rows(&mut ui, high, self.shown.len(), |ui, rows| {
            for i in rows {
                let c = self.shown[i] as usize;
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, high), Sense::CLICK);
                resp.widget_info(|| WidgetInfo::selected(Role::Button, true, self.playing() == Some(c), self.list.name(c)));
                self.row(ui, p, r, self.playing() == Some(c), i == self.at && self.pane == Pane::List, resp.hovered());
                let paint = ui.painter();
                paint.text(pos2(r.left() + 40.0, r.center().y), Align2::RIGHT_CENTER, i + 1, FontId::proportional(11.5), p.dim);
                let x = r.left() + 50.0;
                let fav = self.favourites.contains(&self.key(c));
                let w = r.right() - x - if fav { 30.0 } else { 10.0 };
                if fav {
                    star(paint, pos2(r.right() - 16.0, r.center().y), 7.0, p.accent);
                }
                match self.on_now(c).0 {
                    Some(s) => {
                        line(paint, pos2(x, r.top() + high * 0.3), self.list.name(c), FontId::proportional(14.0), p.text, w);
                        line(paint, pos2(x, r.top() + high * 0.64), &s.title, FontId::proportional(12.0), p.dim, w);
                        progress(paint, p, Rect::from_min_size(pos2(x, r.bottom() - 6.0), vec2(w.min(260.0), 2.5)), s);
                    }
                    None => line(paint, pos2(x, r.center().y), self.list.name(c), FontId::proportional(14.0), p.text, w),
                }
                if resp.clicked() {
                    hit = Some(i);
                }
            }
        });
        if let Some(i) = hit {
            self.pane = Pane::List;
            self.at = i;
            let ctx = ui.ctx().clone();
            self.enter(&ctx, t);
        }
    }
    /// The channel that is on, and why there is no picture if there is none.
    fn picture(&mut self, ui: &mut Ui, r: Rect, t: f64) {
        let ctx = ui.ctx().clone();
        let resp = ui.interact(r, Id::unique("picture"), Sense::CLICK);
        let kind = self.player.kind();
        let state = self.player.state();
        let seen = self.now.as_ref().is_some_and(|n| n.problem.is_none());
        let mut text = String::new();
        let mut busy = false;
        if let Some(n) = &self.now {
            busy = n.problem.is_none() && (n.again_at.is_some() || state == State::Loading);
            text = n.problem.clone().map(|e| format!("This channel does not work now.\n{e}")).unwrap_or_default();
            if kind == Kind::Outside && seen {
                text = "The channel is in its own window.".into();
            }
        }
        if seen && kind == Kind::Behind {
            self.hole = r;
        } else {
            if seen {
                self.hole = r;
            }
            let black = if self.now.is_some() || self.full { Color32::BLACK } else { Color32::from_black_alpha(60) };
            ui.painter().rect_filled(r, 0.0, black);
            if seen && let Some((tex, size)) = self.player.picture(&ctx) {
                let k = (r.width() / size.x).min(r.height() / size.y);
                egui::Image::from_texture((tex.id(), size * k)).paint_at(ui, Rect::from_center_size(r.center(), size * k));
            }
        }
        if busy {
            egui::Spinner::new().size(34.0).color(Color32::WHITE).paint_at(ui, Rect::from_center_size(r.center(), vec2(34.0, 34.0)));
        }
        if !text.is_empty() {
            let g = ui.painter().layout(text, FontId::proportional(14.0), Color32::from_gray(210), r.width() - 30.0);
            ui.painter().galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        }
        if resp.clicked() && self.now.is_some() {
            if self.now.as_ref().is_some_and(|n| n.problem.is_some()) {
                let c = self.playing().unwrap();
                self.play(c, t);
            } else if self.full {
                // The first touch shows what is on, the next one goes back.
                if self.banner > t { self.set_full(&ctx, false, t) } else { self.banner = t + 5.0 }
            } else {
                self.set_full(&ctx, true, t);
            }
        }
    }
    /// Over the large picture: the name and what is on, for a few seconds.
    fn over(&mut self, ui: &mut Ui, p: &Palette, t: f64) {
        let Some(c) = self.playing() else { return };
        if self.banner <= t {
            return;
        }
        ui.ctx().request_repaint_after_secs((self.banner - t) as f32 + 0.01);
        let all = ui.ctx().content_rect();
        let r = Rect::from_min_max(pos2(all.left(), all.bottom() - 132.0), all.max);
        let paint = ui.painter().clone();
        paint.rect_filled(r, 0.0, Color32::from_black_alpha(205));
        hexa_ui::gradient(&paint, Rect::from_min_size(r.min, vec2(r.width(), 3.0)), &TV);
        let (x, w) = (r.left() + 36.0, r.width() - 72.0);
        let place = self.shown.iter().position(|s| *s as usize == c).map_or(String::new(), |i| format!("{}   ", i + 1));
        line(&paint, pos2(x, r.top() + 32.0), &format!("{place}{}", self.list.name(c)), bold(22.0), Color32::WHITE, w - 80.0);
        paint.text(pos2(r.right() - 36.0, r.top() + 32.0), Align2::RIGHT_CENTER, clock(crate::now()), bold(20.0), Color32::WHITE);
        let (now, next) = self.on_now(c);
        if let Some(s) = now {
            line(&paint, pos2(x, r.top() + 62.0), &format!("{}–{}   {}", clock(s.from), clock(s.to), s.title), FontId::proportional(16.0), Color32::from_gray(225), w);
            progress(&paint, p, Rect::from_min_size(pos2(x, r.top() + 78.0), vec2(w.min(420.0), 4.0)), s);
        }
        if let Some(s) = next {
            line(&paint, pos2(x, r.top() + 102.0), &format!("{}   {}", clock(s.from), s.title), FontId::proportional(14.0), Color32::from_gray(165), w);
        }
    }
    /// Below the small picture. Answers where it ends.
    fn about(&mut self, ui: &mut Ui, p: &Palette, r: Rect, short: bool) -> f32 {
        let Some(c) = self.playing().or(self.shown.get(self.at).map(|c| *c as usize).filter(|_| !short)) else { return r.top() };
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("about"));
        ui.set_clip_rect(r);
        let (mut stop, mut last) = (false, false);
        ui.horizontal(|ui| {
            let other = self.save.recent.len() > 1;
            let w = ui.available_width() - if !self.now.is_some() { 0.0 } else if other { 116.0 } else { 60.0 };
            left(ui, w, 26.0, RichText::new(self.list.name(c)).font(bold(16.0)));
            last = self.now.is_some() && other && ui.add(Button::new("Last").sense(Sense::CLICK)).on_hover_text("The channel before this one (L)").clicked();
            stop = self.now.is_some() && ui.add(Button::new("Stop").sense(Sense::CLICK)).clicked();
        });
        let (now, next) = self.on_now(c);
        if let Some(s) = now {
            ui.add(egui::Label::new(RichText::new(format!("{}–{}  {}", clock(s.from), clock(s.to), s.title)).size(14.0)).truncate());
            let (b, _) = ui.allocate_exact_size(vec2(ui.available_width().min(320.0), 4.0), Sense::hover());
            progress(ui.painter(), p, b, s);
            if !short && !s.about.is_empty() {
                ui.label(RichText::new(&*s.about).color(p.dim));
            }
        }
        if !short {
            if let Some(s) = next {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(format!("{}  {}", clock(s.from), s.title)).color(p.dim)).truncate());
            }
            if !self.device.tv && self.player.kind() != Kind::Outside {
                ui.add_space(10.0);
                let mut v = self.save.volume * 100.0;
                if ui.add(egui::Slider::new(&mut v, 0.0..=100.0).text("Volume").fixed_decimals(0)).changed() {
                    self.save.volume = v / 100.0;
                    self.player.volume(self.save.volume);
                }
            }
            if self.device.tv && self.now.is_some() {
                ui.add_space(10.0);
                ui.label(RichText::new("OK or right: large picture").color(p.dim));
            }
        }
        let end = ui.min_rect().bottom();
        if stop {
            self.stop();
        }
        if last {
            let t = ui.input(|i| i.time);
            self.last(t);
        }
        end
    }
    /// Channels from top to bottom, hours from left to right.
    fn timetable(&mut self, ui: &mut Ui, p: &Palette, r: Rect, t: f64) {
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("timetable"));
        ui.set_clip_rect(r);
        ui.spacing_mut().item_spacing.y = 2.0;
        let phone = hexa_ui::narrow(ui.ctx());
        let names = if phone { 104.0 } else { 190.0 };
        // Points for a minute.
        let k = if phone { 3.0 } else { ((r.width() - names) / 180.0).max(3.0) };
        let now = crate::now();
        let from = (now / 1800) as i64 * 1800 + self.shift * 1800;
        let left = r.left() + names;
        let x = |s: Time| left + (s as i64 - from) as f32 / 60.0 * k;
        let (head, _) = ui.allocate_exact_size(vec2(r.width(), 30.0), Sense::hover());
        for i in 0..14 {
            let s = (from + i * 1800) as Time;
            ui.painter().with_clip_rect(Rect::from_min_max(pos2(left, r.top()), r.max)).text(pos2(x(s), head.center().y), Align2::LEFT_CENTER, clock(s), FontId::proportional(12.0), p.dim);
        }
        let buttons = Rect::from_min_size(head.min, vec2(names - 8.0, 28.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(buttons), |ui| {
            let half = buttons.width() / 2.0;
            for (i, (text, by)) in [("Earlier", -1), ("Later", 1)].into_iter().enumerate() {
                let r = Rect::from_min_size(buttons.min + vec2(i as f32 * half, 0.0), vec2(half - 4.0, 26.0));
                ui.spacing_mut().button_padding = vec2(2.0, 2.0);
                if ui.put(r, Button::new(RichText::new(text).size(12.0)).sense(Sense::CLICK).min_size(r.size())).clicked() {
                    self.shift = (self.shift + by * 2).clamp(-4, 92);
                }
            }
        });
        if self.guides.iter().all(|g| g.known() == 0) {
            let text = if self.loading() { "Loading the guide…" } else { self.problems.first().map_or("These channels have no guide. Add a link to one under Lists.", |e| e.as_str()) };
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(text).color(p.dim).size(15.0)));
            if !self.loading() {
                return;
            }
        }
        let high = 44.0;
        let mut area = ScrollArea::vertical().auto_shrink(false);
        if std::mem::take(&mut self.reveal) {
            area = area.vertical_scroll_offset(middle(self.at, high + 2.0, r.height() - 32.0, self.shown.len()));
        }
        let mut hit = None;
        area.show_rows(&mut ui, high, self.shown.len(), |ui, rows| {
            for i in rows {
                let c = self.shown[i] as usize;
                let (q, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, high), Sense::CLICK);
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, self.list.name(c)));
                let on = self.playing() == Some(c);
                self.row(ui, p, q, on, false, resp.hovered());
                line(ui.painter(), q.left_center() + vec2(8.0, 0.0), self.list.name(c), FontId::proportional(13.0), p.text, names - 16.0);
                let grid = ui.painter().with_clip_rect(Rect::from_min_max(pos2(left, q.top()), q.max).intersect(ui.clip_rect()));
                for s in self.shows(c) {
                    let b = Rect::from_min_max(pos2(x(s.from), q.top() + 2.0), pos2(x(s.to) - 2.0, q.bottom() - 2.0));
                    if b.right() < left || b.left() > q.right() {
                        continue;
                    }
                    grid.rect_filled(b, 5.0, if s.from <= now && s.to > now { p.active } else { p.raised });
                    let from = b.left().max(left) + 7.0;
                    line(&grid, pos2(from, b.center().y), &s.title, FontId::proportional(12.5), p.text, b.right() - from - 4.0);
                }
                if i == self.at && self.pane == Pane::List && !self.lists {
                    ui.painter().rect_stroke(q.shrink(1.0), 6.0, Stroke::new(2.5, p.accent), StrokeKind::Inside);
                }
                if resp.clicked() {
                    hit = Some(i);
                }
            }
        });
        if x(now) > left && x(now) < r.right() {
            ui.painter().vline(x(now), head.bottom()..=r.bottom(), Stroke::new(1.5, p.accent));
        }
        if let Some(i) = hit {
            self.at = i;
            self.pane = Pane::List;
            let ctx = ui.ctx().clone();
            self.enter(&ctx, t);
        }
    }

    // Lists -----------------------------------------------------------------------------------

    pub fn add(&mut self, f: &Form) {
        self.message = Some(f.source().map(|s| {
            let text = format!("{} was added.", s.name);
            self.save.sources.retain(|o| o.list != s.list);
            self.save.sources.push(s);
            self.form = Form::default();
            self.store();
            self.reload();
            text
        }));
    }
    fn field(&mut self, f: Field) -> &mut String {
        match f {
            Field::Search => &mut self.search,
            Field::List => &mut self.form.list,
            Field::Guide => &mut self.form.guide,
            Field::Name => &mut self.form.name,
            Field::Server => &mut self.form.server,
            Field::User => &mut self.form.user,
            Field::Password => &mut self.form.password,
        }
    }
    fn input(&mut self, ui: &mut Ui, f: Field, name: &str, hint: &str, w: f32) {
        ui.label(name);
        let high = if hexa_ui::touched(ui.ctx()) || self.device.tv { 36.0 } else { 28.0 };
        if self.device.tv {
            let t = self.field(f).clone();
            let t = if t.is_empty() { RichText::new("Press to type").weak() } else { RichText::new(t) };
            if ui.add_sized([w, high], Button::new(t).truncate()).clicked() {
                self.typing = Some((f, 0, 0));
            }
        } else {
            let r = ui.add_sized([w, high], TextEdit::singleline(self.field(f)).hint_text(hint).align(Align2::LEFT_CENTER));
            r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
        }
    }
    fn lists_window(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        // The page for phones is there while its address is on the screen.
        if self.phone.is_none() && let Some(make) = &self.device.phone {
            let mut r = web_now().to_bits() ^ 0x9E37_79B9_7F4A_7C15 ^ (&raw const self.at as u64);
            let code: String = (0..4)
                .map(|_| {
                    r ^= r << 13;
                    r ^= r >> 7;
                    r ^= r << 17;
                    // Without letters that look alike.
                    b"ABCDEFGHJKMNPQRSTUVWXYZ"[(r >> 20) as usize % 23] as char
                })
                .collect();
            self.phone = Some(make(&ctx, &code));
        }
        if let Some(b) = self.phone.as_mut().and_then(|p| p.take()) {
            self.add(&Form::from_page(&b));
        }
        let w = hexa_ui::fit(&ctx, 640.0);
        let mut close = false;
        let m = Modal::new(Id::unique("lists")).show(&ctx, |ui| {
            ui.set_width(w);
            let high = ctx.content_rect().height() - if self.device.tv { 90.0 } else { 60.0 };
            ui.set_max_height(high);
            ScrollArea::vertical().max_height(high).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if self.save.sources.is_empty() { "Welcome to HexaTV" } else { "Lists of channels" }).font(bold(20.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.save.sources.is_empty() {
                            let r = hexa_ui::primary(ui, &TV, "Watch");
                            if self.device.tv && self.typing.is_none() && unchosen(&r) {
                                r.request_focus();
                            }
                            close = r.clicked();
                        }
                    });
                });
                match &self.message {
                    Some(Ok(t)) => drop(ui.label(RichText::new(t).color(p.accent))),
                    Some(Err(t)) => drop(ui.label(RichText::new(t).color(p.error))),
                    None => {}
                }
                let mut gone = None;
                for (i, s) in self.save.sources.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let n = match self.counts.get(i) {
                            Some(n) => format!("{n} channels"),
                            None if self.loading() => "loading…".into(),
                            None => String::new(),
                        };
                        left(ui, w - 190.0, 30.0, RichText::new(&s.name).font(bold(14.0)));
                        ui.label(RichText::new(n).color(p.dim));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Remove").clicked() {
                                gone = Some(i);
                            }
                        });
                    });
                }
                if let Some(i) = gone {
                    self.save.sources.remove(i);
                    self.message = None;
                    self.store();
                    self.reload();
                }
                for e in &self.problems {
                    ui.label(RichText::new(e).color(p.error));
                }
                let known: usize = self.guides.iter().map(Guide::known).sum();
                if known > 0 {
                    ui.label(RichText::new(format!("The guide knows {known} of {} channels.", self.list.len())).color(p.dim));
                }
                ui.add_space(8.0);
                match self.phone.as_ref().map(|p| p.address()) {
                    Some(Ok(a)) => self.invite(ui, p, &a),
                    Some(Err(e)) => drop(ui.label(RichText::new(format!("Setting up with a phone is not possible: {e}")).color(p.dim))),
                    None => {}
                }
                if self.device.tv {
                    ui.label(RichText::new("Or type it here:").color(p.dim));
                } else {
                    ui.label(RichText::new("Add channels").font(bold(15.0)));
                }
                ui.horizontal(|ui| {
                    for (l, t) in [(false, "I have a link"), (true, "I have a login")] {
                        let r = ui.add(Button::selectable(self.login == l, t).frame_when_inactive(true));
                        if self.device.tv && !l && self.save.sources.is_empty() && self.typing.is_none() && unchosen(&r) {
                            r.request_focus();
                        }
                        if r.clicked() {
                            self.login = l;
                        }
                    }
                });
                if self.login {
                    self.input(ui, Field::Server, "Server", "http://", w);
                    self.input(ui, Field::User, "User name", "", w);
                    self.input(ui, Field::Password, "Password", "", w);
                    self.form.list.clear();
                } else {
                    self.input(ui, Field::List, "Link to the channels (M3U)", "https://", w);
                    self.input(ui, Field::Guide, "Link to the guide (XMLTV), if you have one", "https://", w);
                }
                self.input(ui, Field::Name, "Name, as you like", "", w);
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let add = if self.save.sources.is_empty() { hexa_ui::primary(ui, &TV, "Add") } else { ui.button("Add") };
                    if add.clicked() {
                        let mut f = self.form.clone();
                        if !self.login {
                            f.server.clear();
                        }
                        self.add(&f);
                    }
                    if !self.save.sources.is_empty() && ui.button("Load all again").clicked() {
                        self.message = None;
                        self.reload();
                    }
                    if ui.button(if self.save.light { "Dark" } else { "Light" }).clicked() {
                        self.save.light = !self.save.light;
                        self.store();
                    }
                });
                if !self.save.sources.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        if !self.device.secure && ui.button(if self.save.resume { "Starts with the last channel" } else { "Starts without a channel" }).clicked() {
                            self.save.resume = !self.save.resume;
                            self.store();
                        }
                        ui.label("Times of the guide:");
                        let o = self.save.offset;
                        let mut by = 0;
                        for (name, step) in [("Earlier", -1), ("Later", 1)] {
                            if ui.add_enabled((o + step).abs() <= 24, Button::new(name)).clicked() {
                                by = step;
                            }
                        }
                        ui.label(if o == 0 { "as they are".into() } else { format!("{}{}:{:02} h", if o < 0 { "−" } else { "+" }, o.abs() / 2, o.abs() % 2 * 30) });
                        if by != 0 {
                            self.save.offset += by;
                            self.guides.iter_mut().for_each(|g| g.shift(by as i64 * 1800));
                            self.store();
                        }
                    });
                }
                if self.device.secure {
                    ui.label(RichText::new("In a browser only some channels work, because most providers do not allow it. The HexaTV app has no such limits.").color(p.dim));
                }
                ui.label(RichText::new("HexaTV has no channels of its own. Use lists that you are allowed to watch.").color(p.dim).small());
            });
            // A list goes to what the arrows have reached.
            if let Some(f) = self.reached && let Some(b) = ctx.read_response(f) {
                ui.scroll_to_rect(b.rect, None);
            }
        });
        if (close || m.should_close()) && self.typing.is_none() && !self.save.sources.is_empty() {
            self.lists = false;
            self.message = None;
            self.pane = Pane::List;
            ctx.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
        }
    }
    /// The code to scan, and the same address to type.
    fn invite(&mut self, ui: &mut Ui, p: &Palette, address: &str) {
        if self.qr.as_ref().is_none_or(|q| q.0 != address) {
            self.qr = qrcodegen::QrCode::encode_text(address, qrcodegen::QrCodeEcc::Medium).ok().map(|q| (address.to_string(), q));
        }
        let Some((_, q)) = &self.qr else { return };
        Frame::new().fill(p.raised).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let side = if hexa_ui::narrow(ui.ctx()) { 110.0 } else { 150.0 };
                let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Code to scan"));
                ui.painter().rect_filled(r, 6.0, Color32::WHITE);
                let n = q.size() + 4;
                let k = side / n as f32;
                for y in 0..q.size() {
                    for x in 0..q.size() {
                        if q.get_module(x, y) {
                            ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(x as f32 + 2.0, y as f32 + 2.0) * k, vec2(k + 0.3, k + 0.3)), 0.0, Color32::BLACK);
                        }
                    }
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new("Set up with your phone").font(bold(16.0)));
                    ui.label("Scan the code, or open this address. Your phone has to be in the same Wi-Fi.");
                    ui.add(egui::Label::new(RichText::new(address.trim_start_matches("http://")).font(bold(if hexa_ui::narrow(ui.ctx()) { 14.0 } else { 20.0 })).color(p.accent)).selectable(true));
                    ui.label(RichText::new("Paste your link there, and the channels come up here.").color(p.dim));
                });
            });
        });
        ui.add_space(8.0);
        ui.ctx().request_repaint_after_secs(0.4);
    }

    /// Letters for the arrows of a remote control.
    fn letters(&mut self, ui: &mut Ui, p: &Palette) {
        let ctx = ui.ctx().clone();
        let Some((field, mut row, mut col)) = self.typing else { return };
        let mut press = None;
        let mut done = false;
        let last = LETTERS.len() - 1;
        let wide = |r: usize| if r == last { 3 } else { 10 };
        for e in ctx.input_mut(|i| std::mem::take(&mut i.events)) {
            match e {
                Event::Key { key, pressed: true, .. } => match key {
                    Key::ArrowLeft => col = (col + wide(row) - 1) % wide(row),
                    Key::ArrowRight => col = (col + 1) % wide(row),
                    Key::ArrowUp | Key::ArrowDown => {
                        let new = (row + if key == Key::ArrowUp { last } else { 1 }) % (last + 1);
                        col = if new == last { col * 3 / 10 } else if row == last { col * 4 } else { col };
                        row = new;
                    }
                    Key::Enter => press = Some((row, col)),
                    Key::Backspace => press = Some((last, 1)),
                    Key::Escape => done = true,
                    _ => {}
                },
                // A real keyboard works too.
                Event::Text(t) | Event::Paste(t) => self.field(field).extend(t.chars().filter(|c| !c.is_control())),
                e @ (Event::PointerButton { .. } | Event::PointerMoved(_)) => ctx.input_mut(|i| i.events.push(e)),
                _ => {}
            }
        }
        let now = self.field(field).clone();
        egui::Area::new(Id::unique("letters")).order(egui::Order::Debug).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -20.0)).show(&ctx, |ui| {
            Frame::new().fill(p.window).stroke(Stroke::new(1.0, p.line)).corner_radius(12.0).inner_margin(14.0).show(ui, |ui| {
                ui.set_width(10.0 * 50.0);
                let (r, _) = ui.allocate_exact_size(vec2(500.0, 36.0), Sense::hover());
                ui.painter().rect_filled(r, 6.0, p.bg);
                // The end of a long link is what is being typed.
                let shown: String = now.chars().rev().take(46).collect::<Vec<_>>().into_iter().rev().collect();
                line(ui.painter(), r.left_center() + vec2(10.0, 0.0), &format!("{shown}|"), FontId::proportional(17.0), p.text, 480.0);
                for (y, keys) in LETTERS.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(vec2(500.0, 38.0), Sense::hover());
                    let n = wide(y);
                    for x in 0..n {
                        let k = Rect::from_min_size(r.min + vec2(x as f32 * 500.0 / n as f32, 0.0), vec2(500.0 / n as f32, 38.0)).shrink(2.0);
                        let here = (y, x) == (row, col);
                        let resp = ui.interact(k, Id::unique(("letter", y, x)), Sense::CLICK);
                        ui.painter().rect_filled(k, 6.0, if here { p.select } else { p.raised });
                        if here {
                            ui.painter().rect_stroke(k, 6.0, Stroke::new(2.5, p.accent), StrokeKind::Inside);
                        }
                        let t = if y == last { ["Space", "Delete", "Done"][x].to_string() } else { keys.chars().nth(x).unwrap().to_string() };
                        ui.painter().text(k.center(), Align2::CENTER_CENTER, t, FontId::proportional(17.0), p.text);
                        if resp.clicked() {
                            press = Some((y, x));
                        }
                    }
                }
            });
        });
        match press {
            Some((y, 0)) if y == last => self.field(field).push(' '),
            Some((y, 1)) if y == last => drop(self.field(field).pop()),
            Some((y, _)) if y == last => done = true,
            Some((y, x)) => self.field(field).push(LETTERS[y].chars().nth(x).unwrap()),
            None => {}
        }
        if field == Field::Search && *self.field(field) != now {
            self.stale = true;
            self.shown.clear();
        }
        self.typing = (!done).then_some((field, row, col));
        if done && field == Field::Search {
            self.pane = Pane::List;
        }
        ctx.request_repaint();
    }
}

/// How far to scroll so that a row is in the middle.
fn middle(at: usize, high: f32, room: f32, all: usize) -> f32 {
    (at as f32 * high - (room - high) / 2.0).clamp(0.0, (all as f32 * high - room).max(0.0))
}
/// A text at the left of its place, cut off where that ends.
fn left(ui: &mut Ui, w: f32, h: f32, text: RichText) {
    ui.allocate_ui_with_layout(vec2(w, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(w);
        ui.add(egui::Label::new(text).truncate());
    });
}
fn progress(paint: &egui::Painter, p: &Palette, r: Rect, s: &Show) {
    let k = (crate::now().saturating_sub(s.from)) as f32 / (s.to - s.from).max(1) as f32;
    paint.rect_filled(r, 2.0, p.line);
    paint.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * k.min(1.0), r.height())), 2.0, p.accent);
}
/// Seconds, for measuring.
fn web_now() -> f64 {
    #[cfg(target_arch = "wasm32")]
    return js_sys::Date::now() / 1000.0;
    #[cfg(not(target_arch = "wasm32"))]
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
    /// See-through where the picture is behind the window.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.player.stop();
        self.store();
    }
}
