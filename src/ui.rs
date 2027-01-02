//! The whole interface, rebuilt each frame from engine state.
use crate::dsp;
use crate::engine::{Cmd, Line, Meta, Repeat, Shared, Sleep, State, Status};
use crate::i18n::{LANGS, tr};
use crate::gfx::{BANDS, Color, Face, Gfx, Rect, Scene, rect, white};
use crate::mixer::TAP;
use crate::likes;
use crate::people::{self, Person};
use crate::soloist::{self, Solo};
use crate::update::{self, Update};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

pub type Link = (Arc<Shared>, UnboundedSender<Cmd>);

const SEARCH: char = '\u{e151}';
const HEART: char = '\u{e0f2}';
const BACK: char = '\u{e15f}';
const FWD: char = '\u{e160}';
const SHUFFLE: char = '\u{e15e}';
const REPEAT: char = '\u{e146}';
const REPEAT1: char = '\u{e1fd}';
const VOL: char = '\u{e1ab}';
const MUTE: char = '\u{e1ac}';
const MIC: char = '\u{e349}';
const MAX: char = '\u{e112}';
const MIN: char = '\u{e11a}';
const UP: char = '\u{e070}';
const DOWN: char = '\u{e06d}';
const SPARK: char = '\u{e412}';
const LIST: char = '\u{e2e0}';
const BLEND: char = '\u{e59c}';
const CLOSE: char = '\u{e1b2}';
const FOLDER: char = '\u{e0d7}';
const GEAR: char = '\u{e154}';
const PIP: char = '\u{e3af}';
const TROPHY: char = '\u{e373}';
const MOON: char = '\u{e11e}';
const HOME: char = '\u{e0f5}';
const RETURN: char = '\u{e048}';
const PERSON: char = '\u{e468}';
const MORE: char = '\u{e0b6}';
const LINK: char = '\u{e102}';
const BLOCK: char = '\u{e051}';
const ADD: char = '\u{e23f}';
/// The heart, filled in.
const LIKED: char = '\u{f001}';
const NOTE: char = '\u{e122}';
const RADIO: char = '\u{e142}';
const CHECK: char = '\u{e06c}';
const PHONE: char = '\u{e163}';
const KEY: char = '\u{e4a3}';
const GET: char = '\u{e0b2}';

const SIDE: f32 = 248.0;
const BAR: f32 = 78.0;
const ROW: f32 = 56.0;
/// Height of the picture and title above a list.
const HEAD: f32 = 178.0;
const SCENES: [&str; 14] = [
    "Aurora", "Magazine", "Spotlight", "Orbit", "Tunnel", "Clock", "Covers", "Film", "Stage", "Glass cards", "Ambient",
    "Disc", "Flight", "Messages",
];
/// What moves behind the controls of the player bar.
pub const VISUALS: [&str; 6] = ["Bars", "Wave", "Capsules", "Dots", "Glow", "Off"];
const GLASS: [f32; 3] = [0.075, 0.075, 0.10];
pub const MINI: (f32, f32) = (400.0, 116.0);

/// What the main panel of the library shows.
#[derive(Clone, Copy, PartialEq)]
enum Pane {
    Home,
    /// Connecting Spotify's own player.
    Setup,
    List,
    Year,
    Settings,
    Profile,
    Artist,
}

/// What a small menu is about.
#[derive(Clone)]
enum About {
    Song(String),
    Person(String),
}

/// What choosing a menu line does.
enum Act {
    Do(Cmd),
    Go(Place),
}

/// Somewhere to go back to.
#[derive(Clone, PartialEq)]
enum Place {
    Home,
    List { uri: String, title: String },
    Profile(String),
    Artist { uri: String, name: String },
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Library,
    Player,
    Cinema,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Press {
    Char(char),
    Escape,
    Enter,
    Backspace,
    Left,
    Right,
    Up,
    Down,
    Search,
    Fullscreen,
    Paste,
    Mini,
    Return,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Seek(f32),
    Volume,
    Eq(usize),
    Width,
    Room,
    /// A scroll bar, and how far down its handle it was taken.
    Scroll(Bar, f32),
}

#[derive(Clone, Copy, PartialEq)]
enum Bar {
    Page,
    Playlists,
    Queue,
}

pub struct Ui {
    pub g: Gfx,
    s: Arc<Shared>,
    tx: UnboundedSender<Cmd>,
    pub mouse: (f32, f32),
    pub down: bool,
    pub click: bool,
    /// Where each press landed; one is handled per frame, so slow frames lose none.
    pub presses: std::collections::VecDeque<(f32, f32)>,
    pub wheel: f32,
    pub pointer: bool,
    pub touched: Instant,
    pub fullscreen: bool,
    pub mini: bool,
    /// Set when a press on empty mini-player space should move the window.
    pub grab: bool,
    pane: Pane,
    /// The way here, with how far each page was scrolled.
    trail: Vec<(Place, f32)>,
    /// Where to scroll once the page that was returned to is there.
    resume: Option<f32>,
    /// Which of an artist's song lists are shown in full.
    more: [bool; 2],
    /// The queue is open.
    queue: bool,
    queue_scroll: f32,
    /// It shows what was played last.
    queue_last: bool,
    /// The right button was pressed since the last frame.
    pub right: bool,
    /// Where a menu was opened, and what for.
    menu: Option<((f32, f32), About)>,
    /// Pointer hits in here belong to a panel on top.
    over: Option<Rect>,
    typing_id: bool,
    /// Pointer hits outside this are ignored: rows under the player bar.
    within: Option<Rect>,
    lang: usize,
    view: View,
    scene: usize,
    drag: Drag,
    query: Option<String>,
    modal: bool,
    scroll: f32,
    scroll_to: f32,
    side_scroll: f32,
    /// How far the cover has grown out of the player bar, 0 to 1.
    big: f32,
    /// How far the page can scroll.
    reach: f32,
    /// When a scroll bar last made the rows fly past.
    rush: Option<Instant>,
    listed: String,
    /// Pictures asked for, and when.
    asked: HashMap<String, Instant>,
    muted: f32,
    t: Instant,
    last: Instant,
    playing: bool,
    pos: f32,
    line: f32,
    bands: [f32; BANDS],
    /// The caps above the bars: they jump up with the music, hang, then fall.
    caps: [(f32, f32); BANDS],
    /// How loud the song is overall, so quiet ones move as much as loud ones.
    level: f32,
    /// What the pointer rests on, and since when.
    hover: Option<(u32, Rect, String, Instant)>,
    tip: Option<(u32, Rect, String)>,
    bass: f32,
    palette: [[f32; 3]; 3],
    enter: f32,
    notice: (String, Instant),
}

fn label(code: char, mini: bool) -> &'static str {
    match code {
        SHUFFLE => "Shuffle",
        BACK => "Previous",
        FWD => "Next",
        REPEAT => "Repeat",
        REPEAT1 => "Repeating this song",
        VOL => "Mute",
        MUTE => "Unmute",
        MIC => "Lyrics",
        MAX if mini => "Leave mini player",
        MAX => "Full screen",
        MIN => "Leave full screen",
        DOWN => "Back to library",
        LIST => "Queue",
        HEART => "Save to Liked Songs",
        LIKED => "Remove from Liked Songs",
        SPARK => "Next scene",
        BLEND => "Crossfade",
        PIP => "Mini player",
        CLOSE => "Close",
        MORE => "More",
        RETURN => "Back",
        _ => "",
    }
}

fn clock(ms: f32) -> String {
    let s = (ms.max(0.0) / 1000.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

impl Ui {
    pub fn new(g: Gfx, (s, tx): Link) -> Self {
        let now = Instant::now();
        Ui {
            g, s, tx,
            mouse: (-1.0, -1.0),
            down: false, click: false, presses: Default::default(), wheel: 0.0, pointer: false,
            touched: now,
            fullscreen: false,
            mini: false,
            grab: false,
            pane: Pane::Home,
            trail: vec![], resume: None,
            more: [false; 2], queue: false, queue_scroll: 0.0, queue_last: false,
            right: false, menu: None, over: None,
            typing_id: false,
            within: None,
            lang: 0,
            view: View::Library,
            scene: 0,
            drag: Drag::None,
            query: None,
            modal: false,
            scroll: 0.0, scroll_to: 0.0, side_scroll: 0.0, big: 0.0, reach: 0.0, rush: None,
            listed: String::new(),
            asked: HashMap::new(),
            muted: 0.7,
            t: now, last: now,
            playing: false,
            pos: 0.0, line: 0.0,
            bands: [0.0; BANDS],
            caps: [(0.0, 0.0); BANDS],
            level: 0.6,
            hover: None, tip: None,
            bass: 0.0,
            palette: crate::demo::PALETTE,
            enter: 1.0,
            notice: (String::new(), now),
        }
    }

    pub fn moving(&self) -> bool {
        self.playing || !self.presses.is_empty()
    }
    pub fn lively(&self) -> bool {
        self.playing || self.view != View::Library || self.touched.elapsed().as_secs() < 2
    }
    pub fn idle_cursor(&self) -> bool {
        self.view == View::Cinema && self.touched.elapsed().as_secs() >= 3
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    pub fn drop_files(&mut self, p: Vec<std::path::PathBuf>) {
        self.pane = Pane::List;
        self.go(View::Library);
        self.send(Cmd::Local(p));
    }

    /// Open a page.
    fn show(&mut self, p: Place) {
        self.typing_id = false;
        match p {
            Place::Home => self.pane = Pane::Home,
            Place::List { uri, title } => {
                self.pane = Pane::List;
                self.send(if uri.is_empty() { Cmd::Local(vec![]) } else { Cmd::Open { uri, title } });
            }
            Place::Profile(user) => {
                self.pane = Pane::Profile;
                self.send(Cmd::Profile(user));
            }
            Place::Artist { uri, name } => {
                self.pane = Pane::Artist;
                self.more = [false; 2];
                self.send(Cmd::Artist { uri, name });
            }
        }
        (self.scroll, self.scroll_to) = (0.0, 0.0);
    }

    /// Open a page from another one, which can be returned to.
    fn follow(&mut self, st: &State, to: Place) {
        let here = match self.pane {
            Pane::Home => Place::Home,
            Pane::List => Place::List { uri: st.uri.clone(), title: st.title.clone() },
            Pane::Profile => match &st.profile {
                Some(p) => Place::Profile(p.who.user.clone()),
                None => Place::Home,
            },
            Pane::Artist => match &st.artist {
                Some(a) => Place::Artist { uri: a.who.user.clone(), name: a.who.name.clone() },
                None => Place::Home,
            },
            _ => Place::Home,
        };
        if here != to {
            self.trail.push((here, self.scroll_to));
            if self.trail.len() > 50 {
                self.trail.remove(0);
            }
        }
        self.show(to);
    }

    fn back(&mut self) {
        if let Some((p, at)) = self.trail.pop() {
            self.show(p);
            self.resume = Some(at);
        }
    }

    fn go(&mut self, v: View) {
        self.view = v;
        self.fullscreen = v == View::Cinema;
        self.mini = false;
        self.typing_id = false;
        self.enter = 0.0;
    }

    pub fn key(&mut self, k: Press) {
        if let Some(q) = &mut self.query {
            match k {
                Press::Paste => q.extend(clipboard().chars().filter(|c| !c.is_control()).take(200)),
                Press::Char(c) if q.len() < 120 => q.push(c),
                Press::Backspace => {
                    q.pop();
                }
                Press::Escape | Press::Search => self.query = None,
                Press::Enter => {
                    let q = self.query.take().unwrap_or_default();
                    if let Some(user) = people::account(&q) {
                        self.trail.clear();
                        self.show(Place::Profile(user));
                        self.go(View::Library);
                    } else if let Some(uri) = crate::engine::link(q.trim()).filter(|u| u.contains(":artist:")) {
                        self.trail.clear();
                        self.show(Place::Artist { uri, name: String::new() });
                        self.go(View::Library);
                    } else if !q.trim().is_empty() {
                        self.trail.clear();
                        self.pane = Pane::List;
                        self.send(Cmd::Search(q));
                        self.go(View::Library);
                    }
                }
                _ => {}
            }
            return;
        }
        if self.pane == Pane::Setup && self.view == View::Library && k == Press::Paste {
            let st = self.s.state.lock().unwrap().solo.clone();
            if matches!(st, Solo::NeedKey | Solo::Failed(_)) {
                self.paste_key();
            }
            return;
        }
        if self.typing_id {
            let (on, mut id) = {
                let s = self.s.state.lock().unwrap();
                (s.set.discord, s.set.discord_id.clone())
            };
            match k {
                Press::Char(c) if c.is_ascii_digit() => id.push(c),
                Press::Paste => id = clipboard().chars().filter(|c| c.is_ascii_digit()).collect(),
                Press::Backspace => {
                    id.pop();
                }
                Press::Escape | Press::Enter => self.typing_id = false,
                _ => {}
            }
            id.truncate(20);
            return self.send(Cmd::Discord(on, id));
        }
        let vol = self.s.state.lock().unwrap().set.volume;
        match k {
            Press::Search | Press::Char('/') => self.query = Some(String::new()),
            Press::Escape if self.menu.is_some() => self.menu = None,
            Press::Escape if self.mini => self.mini = false,
            Press::Escape => match self.view {
                View::Cinema => self.go(View::Player),
                View::Player => self.go(View::Library),
                View::Library => self.back(),
            },
            Press::Return if self.view == View::Library && !self.mini => self.back(),
            Press::Mini | Press::Char('m') => {
                let on = !self.mini;
                self.go(if self.view == View::Cinema { View::Player } else { self.view });
                self.mini = on;
            }
            Press::Char(' ') => self.send(Cmd::Toggle),
            Press::Left => self.send(Cmd::Seek((self.pos - 5000.0).max(0.0) as u32)),
            Press::Right => self.send(Cmd::Seek((self.pos + 5000.0) as u32)),
            Press::Up => self.send(Cmd::Volume(vol + 0.05)),
            Press::Down => self.send(Cmd::Volume(vol - 0.05)),
            Press::Char('n') => self.send(Cmd::Next),
            Press::Char('p') => self.send(Cmd::Prev),
            Press::Char('l') => self.go(if self.view == View::Player { View::Library } else { View::Player }),
            Press::Char('v') if self.view == View::Cinema => {
                self.scene = (self.scene + 1) % SCENES.len();
                self.enter = 0.0;
            }
            Press::Char('f') | Press::Fullscreen => {
                self.go(if self.view == View::Cinema { View::Player } else { View::Cinema })
            }
            _ => {}
        }
    }

    /// The pointer is on a panel that lies over what is being drawn.
    fn covered(&self) -> bool {
        self.over.is_some_and(|o| o.has(self.mouse))
    }

    fn hot(&mut self, r: Rect) -> bool {
        let h = !self.modal && self.drag == Drag::None && r.has(self.mouse) && !self.covered() && self.within.is_none_or(|w| w.has(self.mouse));
        self.pointer |= h;
        h
    }

    /// Say what is under the pointer once it has rested there.
    fn name(&mut self, id: u32, r: Rect, t: &'static str) {
        self.tell(id, r, tr(self.lang, t).into());
    }

    fn tell(&mut self, id: u32, r: Rect, t: String) {
        if self.hot(r) && !t.is_empty() {
            self.tip = Some((id, r, t));
        }
    }

    fn draw_tip(&mut self, w: f32, h: f32) {
        let since = self.hover.as_ref().map(|o| (o.0, o.3));
        self.hover = self.tip.take().map(|(id, r, t)| {
            let at = since.filter(|s| s.0 == id).map_or_else(Instant::now, |s| s.1);
            (id, r, t, at)
        });
        let Some((_, r, t, at)) = self.hover.clone() else { return };
        let a = ((at.elapsed().as_secs_f32() - 0.35) / 0.12).clamp(0.0, 1.0);
        if a == 0.0 || self.view == View::Cinema && self.idle_cursor() {
            return;
        }
        let tw = self.g.width(Face::Text, 12.5, &t);
        let y = if r.y > 44.0 { r.y - 34.0 + 4.0 * (1.0 - a) } else { (r.y + r.h + 7.0).min(h - 32.0) };
        let b = rect((r.x + (r.w - tw) / 2.0 - 11.0).clamp(6.0, (w - tw - 28.0).max(6.0)), y, tw + 22.0, 27.0);
        self.g.fade = a;
        self.g.shadow(rect(b.x, b.y + 3.0, b.w, b.h), 9.0, 10.0, [0.0, 0.0, 0.0, 0.35]);
        self.g.glass(b, 9.0, [0.17, 0.17, 0.20, 0.97], 0.5);
        self.g.text(Face::Text, 12.5, b.x + 11.0, b.y + 18.0, white(0.96), &t);
        self.g.fade = 1.0;
    }

    fn icon_button(&mut self, code: char, size: f32, cx: f32, cy: f32, on: bool) -> bool {
        let r = rect(cx - 17.0, cy - 17.0, 34.0, 34.0);
        let hot = self.hot(r);
        if hot {
            self.g.fill(r, 17.0, white(0.10));
        }
        self.name(code as u32, r, label(code, self.mini));
        let c = if on { self.accent(1.0) } else { white(if hot { 1.0 } else { 0.72 }) };
        self.g.icon(code, size, cx, cy, c);
        hot && self.click
    }

    /// Album colour lifted until it reads on dark glass.
    fn accent(&self, a: f32) -> Color {
        let p = self.palette[0];
        let l = p[0] * 0.3 + p[1] * 0.55 + p[2] * 0.15;
        let k = ((0.72 - l) / (1.0 - l)).clamp(0.0, 0.8);
        [p[0] + (1.0 - p[0]) * k, p[1] + (1.0 - p[1]) * k, p[2] + (1.0 - p[2]) * k, a]
    }

    fn glass(&mut self, r: Rect, radius: f32, dark: f32) {
        self.g.shadow(rect(r.x, r.y + 6.0, r.w, r.h), radius, 18.0, [0.0, 0.0, 0.0, 0.28]);
        self.g.glass(r, radius, [GLASS[0], GLASS[1], GLASS[2], dark], 0.42);
    }

    /// Build and draw one frame. False means the glyph atlas was reset: call again.
    pub fn frame(&mut self) -> bool {
        let shared = self.s.clone();
        let mut st = shared.state.lock().unwrap();
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        self.animate(&mut st, dt);
        if self.pane != Pane::Year {
            st.year = None;
        }
        for (id, px) in std::mem::take(&mut st.thumbs) {
            if let Some(px) = px {
                self.g.add_tile(id, px);
            }
        }
        // Playing needs something from the user: show what.
        if std::mem::take(&mut st.refused) {
            (self.pane, self.scroll, self.scroll_to) = (Pane::Setup, 0.0, 0.0);
            self.go(View::Library);
        }
        if let Some(c) = st.cover.take() {
            self.g.set_cover(c.w, c.h, &c.rgba);
        }
        let (w, h) = (self.g.size.0 as f32 / self.g.scale, self.g.size.1 as f32 / self.g.scale);
        let real_mouse = self.mouse;
        if let Some(p) = self.presses.front() {
            (self.click, self.mouse) = (true, *p);
        }
        self.pointer = false;
        self.tip = None;
        self.lang = st.set.lang;
        self.within = None;
        self.over = None;
        if self.menu.is_some() && self.right {
            (self.menu, self.right) = (None, false);
        }
        self.modal = self.query.is_some() || self.menu.is_some();
        self.g.fade = 0.25 + 0.75 * self.enter;
        self.g.clip(None);
        let mut sc = Scene {
            mode: 0,
            time: self.t.elapsed().as_secs_f32(),
            bass: self.bass,
            palette: self.palette,
            bands: self.bands,
            center: (w / 2.0, h / 2.0),
            radius: 100.0,
        };
        if self.mini {
            self.g.fade = 1.0;
            self.mini_player(&st, w, h);
        } else if st.status != Status::Ready && st.list.is_empty() && !st.loading && st.title.is_empty() && st.playlists.is_empty() {
            self.welcome(&st, w, h);
        } else {
            match self.view {
                View::Library => self.library(&st, w, h),
                View::Player => self.player(&st, w, h),
                View::Cinema => self.cinema(&st, w, h, &mut sc),
            }
        }
        self.g.fade = 1.0;
        self.g.clip(None);
        if let Some((at, about)) = self.menu.clone() {
            let rows = match about {
                About::Song(uri) => self.song_menu(&st, uri),
                About::Person(user) => self.person_menu(&user),
            };
            self.popup(&st, at, rows, w, h);
        }
        if let Some(q) = self.query.clone() {
            self.search(&q, w, h);
        }
        self.draw_tip(w, h);
        if !self.down && self.presses.len() <= 1 {
            if let Drag::Seek(f) = self.drag
                && let Some((_, m)) = &st.now
            {
                self.pos = f * m.ms as f32;
                self.send(Cmd::Seek(self.pos as u32));
            }
            self.drag = Drag::None;
        }
        drop(st);
        self.fetch();
        self.mouse = real_mouse;
        let done = self.g.flush(&sc);
        if done {
            self.presses.pop_front();
            self.click = false;
            self.wheel = 0.0;
            self.right = false;
        }
        done
    }

    /// Ask for the pictures this frame lacked, but not for ones flying past.
    fn fetch(&mut self) {
        let want = std::mem::take(&mut self.g.missing);
        if want.is_empty() || (self.scroll_to - self.scroll).abs() > 500.0 || self.rushing() {
            return;
        }
        self.asked.retain(|_, t| t.elapsed().as_secs() < 20);
        let mut new: Vec<String> = vec![];
        for id in want {
            if !self.asked.contains_key(&id) {
                self.asked.insert(id.clone(), Instant::now());
                new.push(id);
            }
        }
        if !new.is_empty() {
            self.send(Cmd::Thumbs(new));
        }
    }

    /// Ask for the details of rows on screen, but not of ones flying past.
    fn need(&self, uris: Vec<String>) {
        if !self.rushing() {
            self.send(Cmd::Need(uris));
        }
    }

    fn rushing(&self) -> bool {
        self.rush.is_some_and(|t| t.elapsed().as_millis() < 150)
    }

    fn paste_key(&mut self) {
        self.send(Cmd::SoloKey(clipboard()));
    }

    /// Start something when nothing has been chosen yet.
    fn start_any(&self, st: &State) {
        if self.pane == Pane::List && !st.list.is_empty() {
            self.send(Cmd::Play(0));
        } else if !st.home.picks.is_empty() {
            self.send(Cmd::PlayThese(st.home.picks.clone(), 0));
        }
    }

    fn animate(&mut self, st: &mut State, dt: f32) {
        let ease = |k: f32| 1.0 - (-dt * k).exp();
        let big = (st.set.big && st.now.is_some()) as u8 as f32;
        self.big += (big - self.big) * ease(13.0);
        if (big - self.big).abs() < 0.002 {
            self.big = big;
        }
        self.playing = st.playing;
        self.enter += (1.0 - self.enter) * ease(10.0);
        for (a, b) in self.palette.as_flattened_mut().iter_mut().zip(st.palette.as_flattened()) {
            *a += (b - *a) * ease(2.0);
        }
        // Audio callbacks advance in steps; glide between them.
        let real = self.s.mixer.position().map_or(0.0, |p| p.1 as f32);
        if st.playing {
            self.pos += dt * 1000.0;
        }
        let d = real - self.pos;
        self.pos = if d.abs() > 200.0 { real } else { self.pos + d * ease(6.0) };

        let cur = st.lyrics.iter().rposition(|l| l.start as f32 <= self.pos + 120.0).map_or(-0.6, |i| i as f32);
        self.line = if (cur - self.line).abs() > 6.0 { cur } else { self.line + (cur - self.line) * ease(7.0) };

        let mut tap = [0.0; TAP];
        self.s.mixer.tap(&mut tap);
        let mut b = spectrum(&tap);
        if self.s.mixer.deaf() {
            // Another program is playing and cannot be heard: move on our own instead.
            let t = self.t.elapsed().as_secs_f32();
            b = std::array::from_fn(|i| {
                let x = i as f32;
                let beat = (1.0 - (t * 2.0).fract()).powi(3) * (1.0 - x / 16.0).max(0.0);
                let hat = (1.0 - (t * 4.0 + 0.5).fract()).powi(4) * (x / 32.0);
                (0.22 + 0.14 * (t * 5.1 + x * 0.55).sin() + 0.10 * (t * 8.3 - x * 0.9).sin() + 0.45 * beat + 0.3 * hat).clamp(0.0, 1.0)
            });
        }
        if !st.playing {
            b = [0.0; BANDS]; // what was last heard would linger
        }
        // Follow the loudest band slowly, then stretch so that hits stand out from what is around them.
        let top = b.iter().copied().fold(0.0, f32::max);
        self.level += (top.max(0.3) - self.level) * ease(if top > self.level { 12.0 } else { 0.5 });
        for (s, v) in self.bands.iter_mut().zip(b) {
            let v = (v / self.level * 0.96).clamp(0.0, 1.0).powf(1.45);
            *s += (v - *s) * ease(if v > *s { 60.0 } else { 15.0 });
        }
        for ((cap, speed), v) in self.caps.iter_mut().zip(self.bands) {
            if v >= *cap {
                (*cap, *speed) = (v, -0.25);
            } else {
                *speed += dt * 3.2;
                *cap = (*cap - speed.max(0.0) * dt).max(v);
            }
        }
        let low = self.bands[1..5].iter().sum::<f32>() / 4.0;
        self.bass += (low - self.bass) * ease(if low > self.bass { 40.0 } else { 9.0 });
        if self.listed != st.title {
            self.listed = st.title.clone();
            (self.scroll, self.scroll_to) = (0.0, 0.0);
        }
        let there = match self.pane {
            Pane::List => !st.loading,
            Pane::Profile => st.profile.as_ref().is_some_and(|p| !p.loading),
            Pane::Artist => st.artist.as_ref().is_some_and(|a| !a.loading),
            _ => true,
        };
        if there && let Some(at) = self.resume.take() {
            (self.scroll, self.scroll_to) = (at, at);
        }
        if self.notice.0 != st.notice {
            self.notice = (st.notice.clone(), Instant::now());
        }
        self.scroll += (self.scroll_to - self.scroll) * ease(18.0);
    }

    fn welcome(&mut self, st: &State, w: f32, h: f32) {
        let (cx, cy) = (w / 2.0, h / 2.0);
        let r = rect(cx - 220.0, cy - 150.0, 440.0, 320.0);
        self.glass(r, 28.0, 0.5);
        self.update_pill(st, rect(cx - 105.0, r.y + r.h + 18.0, 210.0, 38.0));
        let lang = self.lang;
        let mid = |g: &mut Gfx, f, s, y, c, t: &str| {
            let tw = g.width(f, s, t);
            if tw > 390.0 { g.fit(f, s, cx - 195.0, y, 390.0, c, t) } else { g.text(f, s, cx - tw / 2.0, y, c, t) }
        };
        mid(&mut self.g, Face::Bold, 44.0, cy - 66.0, white(1.0), "Lowglow");
        mid(&mut self.g, Face::Text, 15.0, cy - 34.0, white(0.7), tr(lang, "Your Spotify, on a diet"));
        if st.status == Status::SignedOut {
            let b = rect(cx - 120.0, cy + 2.0, 240.0, 48.0);
            let hot = self.hot(b);
            let c = self.accent(if hot { 1.0 } else { 0.9 });
            self.g.fill(b, 24.0, c);
            mid(&mut self.g, Face::Bold, 16.0, cy + 32.0, [0.05, 0.04, 0.09, 1.0], tr(lang, "Sign in with Spotify"));
            if hot && self.click {
                self.send(Cmd::Login);
            }
            let b = rect(cx - 120.0, cy + 60.0, 240.0, 38.0);
            let hot = self.hot(b);
            self.g.glass(b, 19.0, white(if hot { 0.18 } else { 0.09 }), 0.3);
            mid(&mut self.g, Face::Text, 14.0, cy + 84.0, white(0.95), tr(lang, "Play local files"));
            if hot && self.click {
                self.pane = Pane::List;
                self.send(Cmd::Local(vec![]));
            }
        } else {
            let waiting = st.status == Status::SigningIn;
            let t = tr(lang, if waiting { "Waiting for your browser…" } else { "Connecting…" });
            mid(&mut self.g, Face::Bold, 16.0, cy + 18.0, white(0.9), t);
            if waiting {
                let b = rect(cx - 50.0, cy + 34.0, 100.0, 32.0);
                let hot = self.hot(b);
                self.g.glass(b, 16.0, white(if hot { 0.2 } else { 0.1 }), 0.3);
                mid(&mut self.g, Face::Text, 13.5, cy + 55.0, white(0.95), tr(lang, "Cancel"));
                if hot && self.click {
                    self.send(Cmd::Login);
                }
            }
        }
        let note = if st.notice.is_empty() { tr(lang, "Needs Spotify Premium") } else { &st.notice };
        mid(&mut self.g, Face::Text, 13.0, cy + 134.0, white(0.6), note);
    }

    fn library(&mut self, st: &State, w: f32, h: f32) {
        let side = rect(12.0, 12.0, SIDE, h - 24.0);
        self.glass(side, 22.0, 0.42);
        self.g.text(Face::Bold, 20.0, 32.0, 48.0, white(1.0), "Lowglow");
        if let Some(me) = &st.me {
            let b = rect(SIDE - 32.0, 26.0, 30.0, 30.0);
            let hot = self.hot(b);
            self.name(6, b, "Your profile");
            self.face(me, if hot { b.pad(1.0) } else { b });
            if hot && self.click {
                self.trail.clear();
                self.show(Place::Profile(me.user.clone()));
            }
        }
        if !self.trail.is_empty() && self.icon_button(RETURN, 18.0, SIDE - 54.0, 41.0, false) {
            self.back();
        }
        let mut y = 70.0;
        for (code, name) in [(HOME, "Home"), (SEARCH, "Search"), (HEART, "Liked Songs"), (FOLDER, "Local files"), (TROPHY, "Your year"), (GEAR, "Settings")] {
            let r = rect(20.0, y, SIDE - 16.0, 36.0);
            let on = match code {
                TROPHY => self.pane == Pane::Year,
                GEAR => matches!(self.pane, Pane::Settings | Pane::Setup),
                HOME => self.pane == Pane::Home,
                SEARCH => false,
                _ => self.pane == Pane::List && name == st.title,
            };
            let hot = self.hot(r);
            if hot || on {
                self.g.fill(r, 10.0, white(if on { 0.13 } else { 0.06 }));
            }
            let ink = if on { self.accent(1.0) } else { white(0.88) };
            self.g.icon(code, 18.0, 42.0, y + 18.0, ink);
            self.g.text(if on { Face::Bold } else { Face::Text }, 14.5, 64.0, y + 23.0, white(if on { 1.0 } else { 0.92 }), tr(self.lang, name));
            if hot && self.click {
                if code == SEARCH {
                    self.query = Some(String::new());
                    self.click = false; // or the box would take it as a click outside
                } else {
                    (self.scroll, self.scroll_to, self.typing_id) = (0.0, 0.0, false);
                    self.trail.clear();
                    self.pane = match code {
                        TROPHY => Pane::Year,
                        GEAR => Pane::Settings,
                        HOME => Pane::Home,
                        _ => Pane::List,
                    };
                    match code {
                        HEART => self.likes(st),
                        FOLDER => self.send(Cmd::Local(vec![])),
                        TROPHY => self.send(Cmd::Year),
                        _ => {}
                    }
                }
            }
            y += 39.0;
        }
        self.g.fill(rect(32.0, y + 8.0, SIDE - 40.0, 1.0), 0.0, white(0.10));
        self.g.text(Face::Text, 12.5, 32.0, y + 34.0, white(0.55), tr(self.lang, "Playlists"));
        let news = st.update != Update::None;
        if news {
            self.update_pill(st, rect(22.0, h - 62.0, SIDE - 20.0, 38.0));
        }
        let mut area = rect(12.0, y + 44.0, SIDE, h - y - if news { 116.0 } else { 68.0 });
        // The large cover takes its room from the playlists, but leaves some of them.
        let size = (area.h - 62.0).clamp(96.0, SIDE - 16.0);
        let big = rect(12.0 + (SIDE - size) / 2.0, area.y + area.h - size + 4.0, size, size);
        area.h -= (size + 6.0) * self.big;
        if area.has(self.mouse) && !self.modal {
            self.side_scroll -= self.wheel;
        }
        let reach = (st.playlists.len() as f32 * SLOT - area.h).max(0.0);
        self.side_scroll = self.side_scroll.clamp(0.0, reach);
        if let Some(to) = self.scroll_bar(Bar::Playlists, rect(SIDE + 5.0, area.y, 6.0, area.h), self.side_scroll, reach) {
            self.side_scroll = to;
        }
        self.g.clip(Some(area));
        const SLOT: f32 = 46.0;
        for (i, (uri, name)) in st.playlists.iter().enumerate() {
            let r = rect(20.0, area.y + i as f32 * SLOT - self.side_scroll, SIDE - 16.0, SLOT - 2.0);
            if r.y + r.h < area.y || r.y > area.y + area.h {
                continue;
            }
            let on = self.pane == Pane::List && *uri == st.uri;
            let hot = area.has(self.mouse) && self.hot(r);
            if hot || on {
                self.g.fill(r, 10.0, white(if on { 0.13 } else { 0.06 }));
            }
            let c = if on { self.accent(1.0) } else { white(0.86) };
            self.g.tile(st.art.get(uri).map_or("", |a| a), rect(r.x + 5.0, r.y + 5.0, 34.0, 34.0), 7.0, 1.0);
            self.g.fit(Face::Text, 14.0, r.x + 50.0, r.y + 27.0, r.w - 60.0, c, name);
            if hot && self.click && !on {
                self.trail.clear();
                self.show(Place::List { uri: uri.clone(), title: name.clone() });
            }
        }
        self.g.clip(None);

        let x = SIDE + 28.0;
        let mw = w - x - 16.0;
        // Everything ends above the player bar.
        let mut main = rect(x, 0.0, mw, h - BAR - 24.0);
        // The list of what is next stands beside the page, or on it where there is no room.
        let next = self.queue.then(|| rect(w - 316.0, 12.0, 300.0, h - BAR - 40.0));
        if next.is_some() {
            if mw > 820.0 { main.w -= 314.0 } else { self.over = next }
        }
        self.g.clip(Some(main));
        self.within = Some(main);
        self.reach = 0.0;
        match self.pane {
            Pane::Home => self.home(st, main),
            Pane::Setup => self.setup(st, main),
            Pane::List => self.list(st, main),
            Pane::Year => self.year(st, main),
            Pane::Settings => self.settings(st, main),
            Pane::Profile => self.profile(st, main),
            Pane::Artist => self.artist(st, main),
        }
        (self.within, self.over) = (None, None);
        self.g.clip(None);
        let bar = rect(main.x + main.w + 4.0, 14.0, 7.0, main.h - 18.0);
        if let Some(to) = self.scroll_bar(Bar::Page, bar, self.scroll, self.reach) {
            (self.scroll, self.scroll_to) = (to, to);
        }
        if let Some(r) = next {
            self.glass(r, 22.0, if mw > 820.0 { 0.42 } else { 0.94 });
            self.up_next(st, r);
        }
        self.bar(st, rect(x, h - BAR - 16.0, mw, BAR), big);
        self.toast(st, x, mw, h);
    }

    fn list(&mut self, st: &State, main: Rect) {
        let (x, mw) = (main.x, main.w);
        let max = (HEAD + st.list.len() as f32 * ROW + 20.0 - main.h).max(0.0);
        self.reach = max;
        if main.has(self.mouse) && !self.modal && !self.covered() {
            self.scroll_to -= self.wheel;
        }
        self.scroll_to = self.scroll_to.clamp(0.0, max);
        let top = 8.0 - self.scroll;
        let art = rect(x + 8.0, top + 12.0, 140.0, 140.0);
        self.g.shadow(rect(art.x, art.y + 8.0, art.w, art.h), 18.0, 24.0, [0.0, 0.0, 0.0, 0.4]);
        self.picture(st, &st.uri, art, 18.0);
        let tx = art.x + art.w + 24.0;
        let name = self.title(st);
        let size = if self.g.width(Face::Bold, 38.0, &name) > mw - 310.0 { 27.0 } else { 38.0 };
        self.g.fit(Face::Bold, size, tx, top + 88.0, mw - 310.0, white(1.0), &name);
        let sub = match (st.loading, st.list.len()) {
            (true, _) => tr(self.lang, "Loading…").to_string(),
            (_, 1) if self.lang == 0 => "1 song".into(),
            (_, 0) if st.title == "Local files" => tr(self.lang, "Drop music files or a folder onto this window to play them.").into(),
            (_, n) => format!("{n} {}", tr(self.lang, "songs")),
        };
        self.g.fit(Face::Text, 14.0, tx, top + 114.0, mw - 310.0, white(0.62), &sub);
        if let Some(o) = &st.owner {
            let nw = self.g.width(Face::Bold, 13.5, &o.name).min(mw - 350.0);
            let b = rect(tx - 4.0, top + 124.0, nw + 44.0, 30.0);
            let hot = self.hot(b);
            self.name(7, b, "Open profile");
            if hot {
                self.g.fill(b, 15.0, white(0.10));
            }
            self.face(o, rect(tx, b.y + 4.0, 22.0, 22.0));
            self.g.fit(Face::Bold, 13.5, tx + 30.0, b.y + 20.0, nw + 1.0, white(if hot { 1.0 } else { 0.85 }), &o.name);
            if hot && self.click {
                self.follow(st, Place::Profile(o.user.clone()));
                self.click = false;
            }
        }
        if !st.list.is_empty() {
            self.play_all(st, x + mw, top + 88.0, &st.list);
        }
        let first = ((self.scroll - HEAD) / ROW).max(0.0) as usize;
        let count = (main.h / ROW) as usize + 3;
        let mut need = vec![];
        for (i, uri) in st.list.iter().enumerate().skip(first).take(count) {
            let r = rect(x, top + HEAD - 8.0 + i as f32 * ROW, mw, ROW - 4.0);
            if self.song_row(st, i, uri, r, &mut need) {
                self.send(Cmd::Play(i));
            }
        }
        if !need.is_empty() {
            self.need(need);
        }
    }

    /// The big play button of a page, ending at `right`, with shuffle beside it.
    fn play_all(&mut self, st: &State, right: f32, cy: f32, list: &Arc<Vec<String>>) {
        let b = rect(right - 72.0, cy - 28.0, 56.0, 56.0);
        let hot = self.hot(b);
        let c = self.accent(if hot { 1.0 } else { 0.92 });
        self.g.shadow(b, 28.0, 16.0, [c[0], c[1], c[2], 0.35]);
        self.g.fill(b, 28.0, c);
        self.g.play_mark(rect(b.x + 20.0, b.y + 17.0, 20.0, 22.0), [0.05, 0.04, 0.09, 1.0]);
        self.name(8, b, "Play");
        if hot && self.click {
            self.send(Cmd::PlayAll(list.clone()));
        }
        let s = rect(right - 122.0, cy - 19.0, 38.0, 38.0);
        let hot = self.hot(s);
        let on = st.shuffle;
        self.tell(9, s, format!("{}: {}", tr(self.lang, "Shuffle"), tr(self.lang, if on { "On" } else { "Off" })));
        let ink = if on { c } else { white(if hot { 1.0 } else { 0.72 }) };
        self.g.fill(s, 19.0, if on { [c[0], c[1], c[2], 0.20] } else { white(if hot { 0.14 } else { 0.07 }) });
        self.g.icon(SHUFFLE, 18.0, s.x + 19.0, s.y + 19.0, ink);
        if hot && self.click {
            self.send(Cmd::Shuffle);
        }
    }

    /// Artist names, each leading to its page. True if one was clicked.
    fn credits(&mut self, st: &State, m: &Meta, size: f32, x: f32, y: f32, max: f32, a: f32) -> bool {
        if m.artists.is_empty() {
            self.g.fit(Face::Text, size, x, y, max, white(a), &m.artist);
            return false;
        }
        let (mut at, end) = (x, x + max);
        for (i, (name, uri)) in m.artists.iter().enumerate() {
            if i > 0 {
                at = self.g.text(Face::Text, size, at, y, white(a), ", ");
            }
            if at + size > end {
                break;
            }
            let w = self.g.width(Face::Text, size, name).min(end - at);
            let r = rect(at, y - size, w, size * 1.45);
            let hot = self.hot(r);
            self.g.fit(Face::Text, size, at, y, w + 0.5, white(if hot { 1.0 } else { a }), name);
            if hot {
                self.g.fill(rect(at, y + 2.5, w, 1.0), 0.0, white(0.9));
                if self.click {
                    self.click = false;
                    if self.view != View::Library {
                        self.go(View::Library);
                    }
                    self.follow(st, Place::Artist { uri: uri.clone(), name: name.clone() });
                    return true;
                }
            }
            at += w;
        }
        false
    }

    /// A right click on a song opens its menu.
    fn offer(&mut self, r: Rect, uri: &str) {
        if self.right && self.hot(r) {
            self.menu = Some((self.mouse, About::Song(uri.into())));
            self.right = false;
        }
    }

    fn song_menu(&self, st: &State, uri: String) -> Vec<(char, String, Act)> {
        let l = self.lang;
        let mut rows = vec![
            (LIST, tr(l, "Play next").into(), Act::Do(Cmd::PlayNext(uri.clone()))),
            (ADD, tr(l, "Add to queue").into(), Act::Do(Cmd::Enqueue(uri.clone()))),
        ];
        if let Some(likes) = st.likes.as_ref().filter(|_| likes::can(&uri)) {
            let on = likes.contains(&likes::key(&uri));
            let code = if on { LIKED } else { HEART };
            rows.push((code, tr(l, label(code, false)).into(), Act::Do(Cmd::Like(uri.clone(), !on))));
        }
        for (name, uri) in st.meta.get(&uri).into_iter().flat_map(|m| m.artists.iter()).take(3) {
            rows.push((PERSON, format!("{} {name}", tr(l, "Go to")), Act::Go(Place::Artist { uri: uri.clone(), name: name.clone() })));
        }
        rows
    }

    fn person_menu(&self, user: &str) -> Vec<(char, String, Act)> {
        let page = people::page(user);
        vec![
            (LINK, tr(self.lang, "Copy link to profile").into(), Act::Do(Cmd::Copy(page.clone()))),
            // Only Spotify itself can do these.
            (BLOCK, tr(self.lang, "Block or report on Spotify…").into(), Act::Do(Cmd::Browse(page))),
        ]
    }

    fn popup(&mut self, st: &State, at: (f32, f32), rows: Vec<(char, String, Act)>, w: f32, h: f32) {
        self.modal = false;
        let tw = rows.iter().map(|r| self.g.width(Face::Text, 13.5, &r.1)).fold(140.0, f32::max).min(300.0);
        let (bw, bh) = (tw + 62.0, rows.len() as f32 * 36.0 + 12.0);
        let b = rect(at.0.min(w - bw - 8.0), at.1.min(h - bh - 8.0), bw, bh);
        self.g.shadow(rect(b.x, b.y + 8.0, b.w, b.h), 14.0, 24.0, [0.0, 0.0, 0.0, 0.5]);
        self.g.glass(b, 14.0, [0.13, 0.13, 0.16, 0.97], 0.4);
        for (i, (code, text, act)) in rows.into_iter().enumerate() {
            let r = rect(b.x + 6.0, b.y + 6.0 + i as f32 * 36.0, b.w - 12.0, 36.0);
            let hot = self.hot(r);
            if hot {
                self.g.fill(r, 9.0, white(0.12));
            }
            self.g.icon(code, 16.0, r.x + 20.0, r.y + 18.0, white(0.85));
            self.g.fit(Face::Text, 13.5, r.x + 38.0, r.y + 23.0, tw + 1.0, white(0.96), &text);
            if hot && self.click {
                match act {
                    Act::Do(c) => self.send(c),
                    Act::Go(p) => {
                        if self.view != View::Library {
                            self.go(View::Library);
                        }
                        self.follow(st, p);
                    }
                }
            }
        }
        if self.click {
            (self.menu, self.click) = (None, false);
        }
    }

    /// A button that saves this song, or shows that it is saved.
    fn heart(&mut self, st: &State, uri: &str, cx: f32, cy: f32) {
        let Some(l) = st.likes.as_ref().filter(|_| likes::can(uri)) else { return };
        let on = l.contains(&likes::key(uri));
        if self.icon_button(if on { LIKED } else { HEART }, 17.0, cx, cy, on) {
            self.send(Cmd::Like(uri.into(), !on));
        }
    }

    /// The queue: what is coming up, or what was played last.
    fn up_next(&mut self, st: &State, r: Rect) {
        const SLOT: f32 = 52.0;
        let l = self.lang;
        if self.icon_button(CLOSE, 16.0, r.x + r.w - 26.0, r.y + 28.0, false) {
            self.queue = false;
        }
        self.g.text(Face::Bold, 19.0, r.x + 18.0, r.y + 34.0, white(1.0), tr(l, "Queue"));
        let mut x = r.x + 14.0;
        for (last, name) in [(false, "Up next"), (true, "Recently played")] {
            let (after, hit) = self.chip(x, r.y + 50.0, tr(l, name), self.queue_last == last);
            x = after;
            if hit && self.queue_last != last {
                (self.queue_last, self.queue_scroll) = (last, 0.0);
            }
        }
        let last = self.queue_last;
        let list: Vec<&String> = if last {
            st.home.recent.iter().filter(|u| st.now.as_ref().is_none_or(|n| n.0 != **u)).collect()
        } else {
            st.next.iter().collect()
        };
        let area = rect(r.x, r.y + 92.0, r.w, r.h - 100.0);
        if list.is_empty() {
            let t = if last { "Songs you play show up here." } else { "Nothing is waiting. Right-click a song to add it." };
            self.para(13.0, r.x + 18.0, area.y + 18.0, r.w - 36.0, white(0.55), tr(l, t));
            return;
        }
        if area.has(self.mouse) && !self.modal {
            self.queue_scroll -= self.wheel;
        }
        let reach = (list.len() as f32 * SLOT - area.h).max(0.0);
        self.queue_scroll = self.queue_scroll.clamp(0.0, reach);
        if let Some(to) = self.scroll_bar(Bar::Queue, rect(r.x + r.w - 9.0, area.y, 6.0, area.h), self.queue_scroll, reach) {
            self.queue_scroll = to;
        }
        self.g.clip(Some(area));
        let keep = self.within.replace(area);
        let mut need = vec![];
        for (i, uri) in list.into_iter().enumerate() {
            let b = rect(r.x + 8.0, area.y + i as f32 * SLOT - self.queue_scroll, r.w - 22.0, SLOT - 2.0);
            if self.queue_row(st, uri, b, area, last, &mut need) {
                self.send(if last { Cmd::PlayNow(uri.clone()) } else { Cmd::Jump(i, uri.clone()) });
            }
        }
        if !need.is_empty() {
            self.need(need);
        }
        self.within = keep;
        self.g.clip(None);
    }

    /// A song in the queue panel. True if it was clicked.
    fn queue_row(&mut self, st: &State, uri: &String, b: Rect, area: Rect, heart: bool, need: &mut Vec<String>) -> bool {
        if b.y + b.h < area.y || b.y > area.y + area.h {
            return false;
        }
        let hot = self.hot(b);
        if hot {
            self.g.fill(b, 10.0, white(0.08));
        }
        self.offer(b, uri);
        match st.meta.get(uri) {
            Some(m) if !m.name.is_empty() => {
                let w = b.w - if heart { 98.0 } else { 66.0 };
                self.g.tile(&m.thumb, rect(b.x + 6.0, b.y + 5.0, 40.0, 40.0), 8.0, 1.0);
                self.g.fit(Face::Text, 14.0, b.x + 56.0, b.y + 22.0, w, white(0.95), &m.name);
                self.credits(st, m, 12.0, b.x + 56.0, b.y + 39.0, w, 0.58);
                if heart {
                    let (cx, cy) = (b.x + b.w - 21.0, b.y + b.h / 2.0);
                    self.heart(st, uri, cx, cy);
                    if rect(cx - 17.0, cy - 17.0, 34.0, 34.0).has(self.mouse) && likes::can(uri) {
                        return false;
                    }
                }
            }
            known => {
                self.g.fill(rect(b.x + 56.0, b.y + 14.0, 130.0, 9.0), 4.5, white(0.09));
                if known.is_none() {
                    need.push(uri.clone());
                }
            }
        }
        hot && std::mem::take(&mut self.click)
    }

    /// One numbered song. True if it was clicked.
    fn song_row(&mut self, st: &State, i: usize, uri: &String, r: Rect, need: &mut Vec<String>) -> bool {
        let (x, mw) = (r.x, r.w);
        let wide = mw > 620.0;
        let on = st.now.as_ref().is_some_and(|n| n.0 == *uri);
        let hot = self.hot(r);
        if hot || on {
            self.g.fill(r, 12.0, white(if on { 0.12 } else { 0.06 }));
        }
        self.offer(r, uri);
        if on {
            for k in 0..3 {
                let v = if st.playing { 4.0 + 13.0 * self.bands[3 + k * 7] } else { 4.0 };
                let c = self.accent(1.0);
                self.g.fill(rect(x + 17.0 + k as f32 * 5.0, r.y + 34.0 - v, 3.0, v), 1.5, c);
            }
        } else if hot {
            self.g.play_mark(rect(x + 18.0, r.y + 19.0, 12.0, 14.0), white(1.0));
        } else {
            let n = (i + 1).to_string();
            let nw = self.g.width(Face::Text, 13.0, &n);
            self.g.text(Face::Text, 13.0, x + 24.0 - nw / 2.0, r.y + 31.0, white(0.5), &n);
        }
        let thumb = st.meta.get(uri).map_or("", |m| m.thumb.as_str());
        self.g.tile(thumb, rect(x + 46.0, r.y + 5.0, 42.0, 42.0), 8.0, 1.0);
        match st.meta.get(uri) {
            Some(m) if !m.name.is_empty() => {
                let tw = if wide { mw * 0.6 - 116.0 } else { mw - 172.0 };
                let c = if on { self.accent(1.0) } else { white(0.95) };
                self.g.fit(Face::Text, 14.5, x + 102.0, r.y + 23.0, tw, c, &m.name);
                self.credits(st, m, 12.5, x + 102.0, r.y + 41.0, tw, 0.58);
                if wide {
                    self.g.fit(Face::Text, 13.0, x + mw * 0.6, r.y + 31.0, mw * 0.4 - 80.0, white(0.58), &m.album);
                }
                self.g.text(Face::Text, 13.0, x + mw - 52.0, r.y + 31.0, white(0.58), &clock(m.ms as f32));
            }
            known => {
                self.g.fill(rect(x + 102.0, r.y + 14.0, 180.0, 9.0), 4.5, white(0.09));
                self.g.fill(rect(x + 102.0, r.y + 31.0, 110.0, 8.0), 4.0, white(0.06));
                if known.is_none() {
                    need.push(uri.clone());
                }
            }
        }
        hot && self.click
    }

    /// The picture of a list; lists of our own get a coloured one with an icon.
    fn picture(&mut self, st: &State, uri: &str, r: Rect, radius: f32) {
        if let Some(a) = st.art.get(uri) {
            self.g.tile(a, r, radius, 1.0);
            return;
        }
        let (icon, c) = match uri {
            u if u.ends_with(":collection") => (HEART, [0.49, 0.32, 0.93, 1.0]),
            "" if st.title == "Local files" => (FOLDER, [0.20, 0.52, 0.60, 1.0]),
            u if u.contains("radio") || u.contains("37i9") => (RADIO, [0.85, 0.38, 0.40, 1.0]),
            _ => (NOTE, [0.36, 0.38, 0.52, 1.0]),
        };
        self.g.fill(r, radius, c);
        self.g.icon(icon, r.w * 0.42, r.x + r.w / 2.0, r.y + r.h / 2.0, white(0.95));
    }

    fn likes(&mut self, st: &State) {
        self.pane = Pane::List;
        self.send(Cmd::Open { uri: format!("spotify:user:{}:collection", st.user), title: "Liked Songs".into() });
    }

    fn home(&mut self, st: &State, main: Rect) {
        let (x, w, l) = (main.x, main.w, self.lang);
        // Cards share the width evenly.
        let gap = 14.0;
        let n = (((w + gap) / (158.0 + gap)) as usize).max(2);
        let cw = (w + gap) / n as f32 - gap;
        let ch = cw + 52.0;
        let songs = [("Recently played", &st.home.recent), ("From your Liked Songs", &st.home.picks), ("Mixes for you", &st.home.mixes)];
        let shown = songs.iter().filter(|s| !s.1.is_empty()).count() as f32;
        let cols = ((w / 250.0) as usize).clamp(2, 4);
        let quick = (st.playlists.len() + 1).min(cols * 2);
        let rows = st.playlists.len().div_ceil(n) as f32;
        let lists = if st.playlists.is_empty() { 0.0 } else { 46.0 + rows * (ch + 6.0) };
        let qh = quick.div_ceil(cols) as f32 * 70.0;
        let mut y = self.scrolled(main, 84.0 + qh + shown * (ch + 52.0) + lists);

        use chrono::Timelike;
        let hi = match chrono::Local::now().hour() {
            5..12 => "Good morning",
            12..18 => "Good afternoon",
            _ => "Good evening",
        };
        self.g.text(Face::Bold, 34.0, x + 4.0, y + 56.0, white(1.0), tr(l, hi));
        y += 82.0;
        if st.status != Status::Ready && st.playlists.is_empty() {
            let waiting = st.status != Status::SignedOut;
            let t = if waiting { "Connecting…" } else { "Sign in with Spotify" };
            if self.chip(x + 4.0, y, tr(l, t), true).1 && !waiting {
                self.send(Cmd::Login);
            }
            return;
        }

        let qw = (w + 10.0) / cols as f32 - 10.0;
        for i in 0..quick {
            let r = rect(x + (i % cols) as f32 * (qw + 10.0), y + (i / cols) as f32 * 70.0, qw, 60.0);
            let hot = self.hot(r);
            self.g.glass(r, 14.0, white(if hot { 0.16 } else { 0.09 }), 0.12);
            let art = rect(r.x + 6.0, r.y + 6.0, 48.0, 48.0);
            let list = i.checked_sub(1).map(|k| &st.playlists[k]);
            let name = match list {
                Some((uri, name)) => {
                    self.picture(st, uri, art, 10.0);
                    name.as_str()
                }
                None => {
                    self.picture(st, ":collection", art, 10.0);
                    tr(l, "Liked Songs")
                }
            };
            self.g.fit(Face::Bold, 14.0, r.x + 66.0, r.y + 35.0, qw - 78.0, white(0.96), name);
            if hot && self.click {
                match list {
                    Some((uri, name)) => {
                        self.follow(st, Place::List { uri: uri.clone(), title: name.clone() });
                    }
                    None => self.likes(st),
                }
            }
        }
        y += qh;

        let mut need = vec![];
        let empty = Meta::default();
        for (k, (title, list)) in songs.iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            self.g.text(Face::Bold, 20.0, x + 4.0, y + 32.0, white(1.0), tr(l, title));
            y += 46.0;
            for (i, uri) in list.iter().take(n).enumerate() {
                let known = st.meta.get(uri);
                if known.is_none() {
                    need.push(uri.clone());
                }
                let m = known.map_or(&empty, |m| m);
                let r = rect(x + i as f32 * (cw + gap), y, cw, ch);
                let mix = k == 2;
                let sub = if mix { tr(l, "Songs like this one") } else { "" };
                self.offer(r, uri);
                let hit = self.tile_card(r, &m.name, sub, mix, |g, a| {
                    g.tile(&m.thumb, a, 12.0, 1.0);
                });
                if !mix && self.credits(st, m, 12.5, r.x + 2.0, r.y + cw + 39.0, cw - 4.0, 0.58) {
                    return;
                }
                if hit && mix {
                    self.pane = Pane::List;
                    let name = if m.name.is_empty() { "Mix".into() } else { format!("{} · Mix", m.name) };
                    self.send(Cmd::Radio { uri: uri.clone(), name });
                } else if hit {
                    self.send(Cmd::PlayThese(Arc::new(list.to_vec()), i));
                }
            }
            y += ch + 6.0;
        }
        if !need.is_empty() {
            self.need(need);
        }

        if st.playlists.is_empty() {
            return;
        }
        self.g.text(Face::Bold, 20.0, x + 4.0, y + 32.0, white(1.0), tr(l, "Playlists"));
        y += 46.0;
        for (i, (uri, name)) in st.playlists.iter().enumerate() {
            let r = rect(x + (i % n) as f32 * (cw + gap), y + (i / n) as f32 * (ch + 6.0), cw, ch);
            if r.y > main.h || r.y + r.h < 0.0 {
                continue;
            }
            let art = st.art.get(uri).map_or("", |a| a);
            if self.tile_card(r, name, "", true, |g, a| {
                g.tile(art, a, 12.0, 1.0);
            }) {
                self.follow(st, Place::List { uri: uri.clone(), title: name.clone() });
            }
        }
    }

    /// Someone's round picture, or their initial.
    fn face(&mut self, p: &Person, r: Rect) {
        if !p.art.is_empty() && self.g.tile(&p.art, r, r.w / 2.0, 1.0) {
            return;
        }
        // The same person always gets the same colour.
        let n = p.user.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
        let c = [[0.36, 0.42, 0.86], [0.78, 0.36, 0.52], [0.24, 0.58, 0.56], [0.80, 0.50, 0.28], [0.54, 0.38, 0.80]][n as usize % 5];
        self.g.fill(r, r.w / 2.0, [c[0], c[1], c[2], 1.0]);
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        match p.name.chars().next().filter(|c| c.is_alphanumeric()) {
            Some(ch) => {
                let (t, size) = (ch.to_uppercase().to_string(), r.w * 0.44);
                let tw = self.g.width(Face::Bold, size, &t);
                self.g.text(Face::Bold, size, cx - tw / 2.0, cy + size * 0.36, white(0.96), &t);
            }
            None => self.g.icon(PERSON, r.w * 0.5, cx, cy, white(0.96)),
        }
    }

    /// Someone's page: their public playlists and the people around them.
    fn profile(&mut self, st: &State, main: Rect) {
        let (x, w, l) = (main.x, main.w, self.lang);
        let Some(p) = st.profile.clone() else { return };
        let gap = 14.0;
        let grid = |min: f32| {
            let n = (((w + gap) / (min + gap)) as usize).max(2);
            (n, (w + gap) / n as f32 - gap)
        };
        let ((n, cw), (pn, pw)) = (grid(158.0), grid(118.0));
        let (ch, ph) = (cw + 36.0, pw + 34.0);
        let tall = |count: usize, n: usize, h: f32| if count == 0 { 0.0 } else { 46.0 + count.div_ceil(n) as f32 * (h + 8.0) };
        let y0 = self.scrolled(main, 190.0 + tall(p.lists.len(), n, ch) + tall(p.follows.len(), pn, ph) + tall(p.fans.len(), pn, ph));
        let top = y0 + 8.0;
        let face = rect(x + 8.0, top + 12.0, 140.0, 140.0);
        self.g.shadow(rect(face.x, face.y + 8.0, face.w, face.h), 70.0, 24.0, [0.0, 0.0, 0.0, 0.4]);
        self.face(&p.who, face);
        let (tx, room) = (face.x + face.w + 24.0, w - 190.0);
        self.g.text(Face::Text, 13.0, tx, top + 50.0, white(0.62), tr(l, "Profile"));
        let size = if self.g.width(Face::Bold, 38.0, &p.who.name) > room { 27.0 } else { 38.0 };
        self.g.fit(Face::Bold, size, tx, top + 92.0, room, white(1.0), &p.who.name);
        let mut facts = vec![];
        if p.loading {
            facts.push(tr(l, "Loading…").to_string());
        } else if p.failed {
            facts.push(tr(l, "Spotify did not show this profile.").to_string());
        } else {
            let one = |n: u64, a: &'static str, many: &'static str| format!("{n} {}", tr(l, if n == 1 { a } else { many }));
            facts.push(one(p.lists.len() as u64, "public playlist", "public playlists"));
            facts.extend(p.followers.map(|n| one(n, "follower", "followers")));
            facts.extend(p.following.map(|n| format!("{n} {}", tr(l, "following"))));
        }
        self.g.fit(Face::Text, 14.0, tx, top + 120.0, room, white(0.62), &facts.join("  ·  "));
        if p.failed && self.chip(tx, top + 132.0, tr(l, "Try again"), true).1 {
            self.send(Cmd::Profile(p.who.user.clone()));
        }
        let me = st.me.as_ref().map_or(&st.user, |m| &m.user) == &p.who.user;
        if !p.failed && !p.loading && !me {
            let next = self.follow_button(tx, top + 134.0, &p.who, p.mine);
            if self.icon_button(MORE, 18.0, next + 14.0, top + 150.0, false) {
                self.menu = Some(((next, top + 172.0), About::Person(p.who.user.clone())));
                self.click = false;
            }
        }

        let mut y = y0 + 182.0;
        let seen = |r: Rect| r.y < main.y + main.h && r.y + r.h > main.y;
        if !p.lists.is_empty() {
            self.g.text(Face::Bold, 20.0, x + 4.0, y + 24.0, white(1.0), tr(l, "Public playlists"));
            y += 40.0;
            for (i, (uri, name, art)) in p.lists.iter().enumerate() {
                let r = rect(x + (i % n) as f32 * (cw + gap), y + (i / n) as f32 * (ch + 8.0), cw, ch);
                if seen(r) && self.tile_card(r, name, "", true, |g, a| {
                    g.tile(art, a, 12.0, 1.0);
                }) {
                    self.follow(st, Place::List { uri: uri.clone(), title: name.clone() });
                }
            }
            y += p.lists.len().div_ceil(n) as f32 * (ch + 8.0) + 6.0;
        }
        for (title, who) in [("Following", &p.follows), ("Followers", &p.fans)] {
            if who.is_empty() {
                continue;
            }
            self.g.text(Face::Bold, 20.0, x + 4.0, y + 24.0, white(1.0), tr(l, title));
            y += 40.0;
            if let Some(o) = self.people(who, rect(x, y, pw, ph), pn, gap, main) {
                self.follow(st, Place::Profile(o.user.clone()));
            }
            y += who.len().div_ceil(pn) as f32 * (ph + 8.0) + 6.0;
        }
    }

    /// Rows of round pictures; `first` is where the first one goes. Returns who was clicked.
    fn people<'a>(&mut self, who: &'a [Person], first: Rect, n: usize, gap: f32, main: Rect) -> Option<&'a Person> {
        let (pw, ph) = (first.w, first.h);
        let mut went = None;
        for (i, o) in who.iter().enumerate() {
            let r = rect(first.x + (i % n) as f32 * (pw + gap), first.y + (i / n) as f32 * (ph + 8.0), pw, ph);
            if r.y > main.y + main.h || r.y + r.h < main.y {
                continue;
            }
            let hot = self.hot(r);
            if hot {
                self.g.fill(r.pad(6.0), 16.0, white(0.08));
            }
            self.face(o, rect(r.x + 8.0, r.y + 4.0, pw - 16.0, pw - 16.0));
            let tw = self.g.width(Face::Bold, 13.5, &o.name).min(pw - 4.0);
            self.g.fit(Face::Bold, 13.5, r.x + (pw - tw) / 2.0, r.y + pw + 12.0, pw - 3.0, white(0.96), &o.name);
            if hot && self.click {
                self.click = false;
                went = Some(o);
            }
        }
        went
    }

    /// Returns the x after it.
    fn follow_button(&mut self, x: f32, y: f32, who: &Person, on: bool) -> f32 {
        let (next, hit) = self.chip(x, y, tr(self.lang, if on { "Unfollow" } else { "Follow" }), !on);
        if hit {
            self.send(Cmd::Follow(who.user.clone(), !on));
        }
        next
    }

    fn artist(&mut self, st: &State, main: Rect) {
        let (x, w, l) = (main.x, main.w, self.lang);
        let Some(a) = st.artist.clone() else { return };
        let gap = 14.0;
        let grid = |min: f32| {
            let n = (((w + gap) / (min + gap)) as usize).max(2);
            (n, (w + gap) / n as f32 - gap)
        };
        let ((n, cw), (pn, pw)) = (grid(158.0), grid(118.0));
        let (ch, ph) = (cw + 52.0, pw + 34.0);
        let songs = [("Popular", &a.top, 5), ("Songs you like", &a.liked, 5)];
        let rows = |k: usize, l: &Vec<String>, few: usize| if self.more[k] { l.len() } else { l.len().min(few) };
        let shown = [rows(0, &a.top, 5), rows(1, &a.liked, 5)];
        let block = |count: usize, len: usize| if len == 0 { 0.0 } else { 50.0 + count as f32 * ROW + if len > 5 { 46.0 } else { 6.0 } };
        let tall = |count: usize, n: usize, h: f32| if count == 0 { 0.0 } else { 46.0 + count.div_ceil(n) as f32 * (h + 8.0) };
        let y0 = self.scrolled(
            main,
            190.0 + block(shown[0], a.top.len()) + block(shown[1], a.liked.len()) + tall(a.albums.len(), n, ch) + tall(a.singles.len(), n, ch) + tall(a.similar.len(), pn, ph),
        );
        let top = y0 + 8.0;
        let face = rect(x + 8.0, top + 12.0, 140.0, 140.0);
        self.g.shadow(rect(face.x, face.y + 8.0, face.w, face.h), 70.0, 24.0, [0.0, 0.0, 0.0, 0.4]);
        self.face(&a.who, face);
        let (tx, room) = (face.x + face.w + 24.0, w - 310.0);
        self.g.text(Face::Text, 13.0, tx, top + 50.0, white(0.62), tr(l, "Artist"));
        let size = if self.g.width(Face::Bold, 38.0, &a.who.name) > room { 27.0 } else { 38.0 };
        self.g.fit(Face::Bold, size, tx, top + 92.0, room, white(1.0), &a.who.name);
        let facts = if a.loading {
            tr(l, "Loading…").to_string()
        } else if a.failed {
            tr(l, "Spotify did not show this artist.").to_string()
        } else {
            let one = |n: usize, a: &'static str, many: &'static str| (n > 0).then(|| format!("{n} {}", tr(l, if n == 1 { a } else { many })));
            let f = [one(a.albums.len(), "album", "albums"), one(a.singles.len(), "single or EP", "singles and EPs"), one(a.liked.len(), "liked song", "liked songs")];
            f.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
        };
        self.g.fit(Face::Text, 14.0, tx, top + 120.0, room, white(0.62), &facts);
        if a.failed && self.chip(tx, top + 132.0, tr(l, "Try again"), true).1 {
            self.send(Cmd::Artist { uri: a.who.user.clone(), name: a.who.name.clone() });
        }
        if !a.failed && !a.loading {
            self.follow_button(tx, top + 134.0, &a.who, a.mine);
        }
        if !a.top.is_empty() {
            self.play_all(st, x + w, top + 88.0, &Arc::new(a.top.clone()));
        }

        let mut y = y0 + 182.0;
        let seen = |r: Rect| r.y < main.y + main.h && r.y + r.h > main.y;
        let mut need = vec![];
        for (k, (title, list, few)) in songs.into_iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            self.g.text(Face::Bold, 20.0, x + 4.0, y + 24.0, white(1.0), tr(l, title));
            y += 40.0;
            for (i, uri) in list.iter().enumerate().take(shown[k]) {
                let r = rect(x, y + i as f32 * ROW, w, ROW - 4.0);
                if seen(r) && self.song_row(st, i, uri, r, &mut need) {
                    self.send(Cmd::PlayThese(Arc::new(list.clone()), i));
                }
            }
            y += shown[k] as f32 * ROW + 6.0;
            if list.len() > few {
                if self.chip(x + 4.0, y, tr(l, if self.more[k] { "Show less" } else { "Show more" }), false).1 {
                    self.more[k] = !self.more[k];
                }
                y += 40.0;
            }
            y += 4.0;
        }
        if !need.is_empty() {
            self.need(need);
        }
        for (title, list) in [("Albums", &a.albums), ("Singles and EPs", &a.singles)] {
            if list.is_empty() {
                continue;
            }
            self.g.text(Face::Bold, 20.0, x + 4.0, y + 24.0, white(1.0), tr(l, title));
            y += 40.0;
            for (i, d) in list.iter().enumerate() {
                let r = rect(x + (i % n) as f32 * (cw + gap), y + (i / n) as f32 * (ch + 8.0), cw, ch);
                if seen(r) && self.tile_card(r, &d.name, &d.year, true, |g, a| {
                    g.tile(&d.art, a, 12.0, 1.0);
                }) {
                    self.click = false;
                    self.follow(st, Place::List { uri: d.uri.clone(), title: d.name.clone() });
                }
            }
            y += list.len().div_ceil(n) as f32 * (ch + 8.0) + 6.0;
        }
        if !a.similar.is_empty() {
            self.g.text(Face::Bold, 20.0, x + 4.0, y + 24.0, white(1.0), tr(l, "Similar artists"));
            if let Some(o) = self.people(&a.similar, rect(x, y + 40.0, pw, ph), pn, gap, main) {
                self.follow(st, Place::Artist { uri: o.user.clone(), name: o.name.clone() });
            }
        }
    }

    /// A square picture with two lines under it. `opens` ones lead to a list; the others play.
    fn tile_card(&mut self, r: Rect, name: &str, sub: &str, opens: bool, art: impl FnOnce(&mut Gfx, Rect)) -> bool {
        let hot = self.hot(r);
        if hot {
            self.g.fill(r.pad(6.0), 16.0, white(0.08));
        }
        let a = rect(r.x, r.y, r.w, r.w);
        art(&mut self.g, a);
        if hot && !opens {
            let b = rect(a.x + a.w - 50.0, a.y + a.h - 50.0, 40.0, 40.0);
            let c = self.accent(1.0);
            self.g.shadow(b, 20.0, 12.0, [0.0, 0.0, 0.0, 0.5]);
            self.g.fill(b, 20.0, c);
            self.g.play_mark(rect(b.x + 14.0, b.y + 12.0, 14.0, 16.0), [0.05, 0.04, 0.09, 1.0]);
        }
        if name.is_empty() {
            self.g.fill(rect(r.x + 2.0, a.y + a.h + 12.0, r.w * 0.7, 9.0), 4.5, white(0.09));
        } else {
            self.g.fit(Face::Bold, 13.5, r.x + 2.0, a.y + a.h + 21.0, r.w - 4.0, white(0.96), name);
            self.g.fit(Face::Text, 12.5, r.x + 2.0, a.y + a.h + 39.0, r.w - 4.0, white(0.58), sub);
        }
        hot && self.click
    }

    /// Words wrapped to `max`; returns the y after the last row.
    fn para(&mut self, size: f32, x: f32, mut y: f32, max: f32, c: Color, t: &str) -> f32 {
        let mut row = String::new();
        for word in t.split(' ') {
            let longer = if row.is_empty() { word.to_string() } else { format!("{row} {word}") };
            if self.g.width(Face::Text, size, &longer) > max && !row.is_empty() {
                self.g.text(Face::Text, size, x, y, c, &row);
                y += size * 1.45;
                row = word.to_string();
            } else {
                row = longer;
            }
        }
        self.g.text(Face::Text, size, x, y, c, &row);
        y + size * 1.45
    }

    /// Three steps to playing through Spotify's own player.
    fn setup(&mut self, st: &State, main: Rect) {
        let (x, w, l) = (main.x, main.w.min(760.0), self.lang);
        let mut y = self.scrolled(main, 690.0);
        self.g.text(Face::Bold, 34.0, x + 4.0, y + 56.0, white(1.0), tr(l, "Spotify's own player"));
        y = self.para(14.5, x + 4.0, y + 88.0, w - 20.0, white(0.72), tr(l, "Spotify does not let every account play through other apps' built-in players. If songs stay silent, use Spotify's official player, Soloist, instead. Lowglow stays your remote, library and visuals."));
        y += 6.0;
        if st.solo == Solo::Off {
            if self.chip(x + 4.0, y, tr(l, "Set up Spotify's player"), true).1 {
                self.send(Cmd::SoloOn(true));
            }
            return;
        }
        let have = !matches!(st.solo, Solo::Missing | Solo::Downloading(_));
        let keyed = have && !matches!(st.solo, Solo::NeedKey | Solo::Failed(_));
        let ready = st.solo == Solo::Ready;
        let steps: [(char, &'static str, &'static str, bool, bool); 3] = [
            (GET, "Get the player", "A small download straight from Spotify. By downloading it you accept Spotify's terms for it.", have, !have),
            (KEY, "Add your key", "Open Spotify's page, sign in, make a Soloist key and copy it. Then come back and paste it here. It needs Premium and stays on this computer.", keyed, have && !keyed),
            (PHONE, "Pick Lowglow once", "Open the Spotify app on your phone or computer, on the same Wi-Fi. Play anything, tap the devices icon and choose Lowglow. If Windows asks about network access, allow it.", ready, keyed && !ready),
        ];
        for (i, (icon, title, text, done, now)) in steps.into_iter().enumerate() {
            let r = rect(x, y, w, 140.0);
            self.g.glass(r, 20.0, [GLASS[0], GLASS[1], GLASS[2], if now { 0.62 } else { 0.35 }], if now { 0.6 } else { 0.2 });
            let c = if done || now { self.accent(1.0) } else { white(0.4) };
            self.g.fill(rect(x + 20.0, y + 20.0, 44.0, 44.0), 22.0, [c[0], c[1], c[2], 0.18]);
            self.g.icon(if done { CHECK } else { icon }, 20.0, x + 42.0, y + 42.0, c);
            self.g.text(Face::Bold, 16.0, x + 82.0, y + 34.0, white(if done || now { 1.0 } else { 0.55 }), tr(l, title));
            self.para(13.5, x + 82.0, y + 56.0, w - 110.0, white(if now { 0.75 } else { 0.45 }), tr(l, text));
            let (bx, by) = (x + 82.0, y + 92.0);
            match (i, now) {
                (0, true) => match st.solo {
                    Solo::Downloading(p) => {
                        self.g.fill(rect(bx, by + 14.0, 260.0, 5.0), 2.5, white(0.15));
                        self.g.fill(rect(bx, by + 14.0, 2.6 * p as f32, 5.0), 2.5, c);
                        self.g.text(Face::Text, 13.0, bx + 274.0, by + 21.0, white(0.8), &format!("{p}%"));
                    }
                    _ => {
                        if self.chip(bx, by, tr(l, "Download from Spotify"), true).1 {
                            self.send(Cmd::SoloGet);
                        }
                    }
                },
                (1, true) => {
                    let (nx, hit) = self.chip(bx, by, tr(l, "Open Spotify's page"), false);
                    if hit {
                        self.send(Cmd::Browse(soloist::KEY_PAGE.into()));
                    }
                    if self.chip(nx, by, tr(l, "Paste key"), true).1 {
                        self.paste_key();
                    }
                }
                (2, true) => {
                    let t = if st.solo == Solo::Pairing { "Waiting for you to pick Lowglow…" } else { "Starting…" };
                    let dots = 0.6 + 0.4 * (self.t.elapsed().as_secs_f32() * 3.0).sin();
                    self.g.text(Face::Bold, 13.5, bx, by + 21.0, [c[0], c[1], c[2], dots], tr(l, t));
                }
                _ => {}
            }
            y += 152.0;
        }
        if let Solo::Failed(why) = &st.solo {
            y = self.para(13.5, x + 4.0, y + 14.0, w - 20.0, [1.0, 0.72, 0.66, 1.0], why);
        }
        let mut cx = x + 4.0;
        if ready {
            let (nx, hit) = self.chip(cx, y + 4.0, tr(l, "Start listening"), true);
            if hit {
                self.pane = Pane::Home;
            }
            cx = nx;
        } else if matches!(st.solo, Solo::Failed(_)) {
            let (nx, hit) = self.chip(cx, y + 4.0, tr(l, "Try again"), true);
            if hit {
                self.send(Cmd::SoloOn(true));
            }
            cx = nx;
        }
        if self.chip(cx, y + 4.0, tr(l, "Use the built-in player"), false).1 {
            self.send(Cmd::SoloOn(false));
        }
        self.para(12.5, x + 4.0, y + 62.0, w - 20.0, white(0.5), tr(l, "The equalizer, effects and crossfade work with the built-in player only."));
    }

    fn title(&self, st: &State) -> String {
        match st.title.as_str() {
            "Liked Songs" => tr(self.lang, "Liked Songs").into(),
            "Local files" => tr(self.lang, "Local files").into(),
            t => t.into(),
        }
    }

    fn toast(&mut self, st: &State, x: f32, mw: f32, h: f32) {
        let age = self.notice.1.elapsed().as_secs_f32();
        if !st.notice.is_empty() && age < 7.0 {
            self.g.fade *= (7.0 - age).min(1.0);
            let tw = self.g.width(Face::Text, 13.0, &st.notice).min(mw - 60.0);
            let r = rect(x + (mw - tw) / 2.0 - 18.0, h - BAR - 64.0, tw + 36.0, 36.0);
            self.glass(r, 18.0, 0.8);
            self.g.fit(Face::Text, 13.0, r.x + 18.0, r.y + 23.0, tw + 1.0, white(0.95), &st.notice);
        }
    }

    fn slider(&mut self, r: Rect, f: f32) -> Option<f32> {
        let hot = self.hot(r.pad(8.0));
        let held = self.drag != Drag::None && r.pad(12.0).has((self.mouse.0.clamp(r.x, r.x + r.w), self.mouse.1));
        let t = if hot || held { r.h + 2.0 } else { r.h };
        let (y, knob) = (r.y + (r.h - t) / 2.0, r.x + r.w * f);
        self.g.fill(rect(r.x, y, r.w, t), t / 2.0, white(0.18));
        self.g.fill(rect(r.x, y, (r.w * f).max(t), t), t / 2.0, white(if hot || held { 1.0 } else { 0.85 }));
        if hot || held {
            self.g.shadow(rect(knob - 7.0, r.y + r.h / 2.0 - 6.0, 14.0, 14.0), 7.0, 5.0, [0.0, 0.0, 0.0, 0.4]);
            self.g.fill(rect(knob - 7.0, r.y + r.h / 2.0 - 7.0, 14.0, 14.0), 7.0, white(1.0));
        }
        (hot && self.click).then(|| ((self.mouse.0 - r.x) / r.w).clamp(0.0, 1.0))
    }

    /// A handle to scroll with, along `r`, for something that is at `at` and can move by `reach`.
    /// Returns where it was dragged to.
    fn scroll_bar(&mut self, which: Bar, r: Rect, at: f32, reach: f32) -> Option<f32> {
        if reach <= 1.0 {
            return None;
        }
        let tall = (r.h * r.h / (r.h + reach)).max(44.0).min(r.h);
        let room = (r.h - tall).max(1.0);
        let mut top = r.y + room * (at / reach).clamp(0.0, 1.0);
        let hot = self.hot(rect(r.x - 4.0, r.y, r.w + 8.0, r.h));
        if hot && self.click {
            let on = (top..top + tall).contains(&self.mouse.1);
            // Beside the handle, it comes to the pointer.
            self.drag = Drag::Scroll(which, if on { self.mouse.1 - top } else { tall / 2.0 });
            self.click = false;
        }
        let mut to = None;
        if let Drag::Scroll(w, grip) = self.drag
            && w == which
        {
            self.pointer = true;
            let f = ((self.mouse.1 - grip - r.y) / room).clamp(0.0, 1.0);
            top = r.y + room * f;
            if (f * reach - at).abs() > 150.0 {
                self.rush = Some(Instant::now());
            }
            to = Some(f * reach);
        }
        let a = if to.is_some() { 0.75 } else if hot { 0.55 } else { 0.28 };
        self.g.fill(r, r.w / 2.0, white(if hot || to.is_some() { 0.10 } else { 0.05 }));
        self.g.fill(rect(r.x, top, r.w, tall), r.w / 2.0, white(a));
        to
    }

    fn seek_bar(&mut self, st: &State, x: f32, y: f32, w: f32) {
        let ms = st.now.as_ref().map_or(0, |n| n.1.ms) as f32;
        let r = rect(x + 44.0, y - 2.0, w - 88.0, 4.0);
        let at = |m: (f32, f32)| ((m.0 - r.x) / r.w).clamp(0.0, 1.0);
        if matches!(self.drag, Drag::Seek(_)) {
            self.drag = Drag::Seek(at(self.mouse));
        }
        let f = match self.drag {
            Drag::Seek(f) => f,
            _ if ms > 0.0 => (self.pos / ms).clamp(0.0, 1.0),
            _ => 0.0,
        };
        if let Some(f) = self.slider(r, f)
            && ms > 0.0
        {
            self.drag = Drag::Seek(f);
        }
        if ms > 0.0 {
            let x = self.mouse.0.clamp(r.x, r.x + r.w);
            let there = clock(at(self.mouse) * ms);
            if self.hot(r.pad(8.0)) {
                self.tip = Some((2, rect(x, r.y - 6.0, 0.0, 16.0), there));
            }
        }
        let (a, b) = (clock(f * ms), clock(ms));
        let aw = self.g.width(Face::Text, 12.0, &a);
        self.g.text(Face::Text, 12.0, r.x - 12.0 - aw, y + 4.5, white(0.7), &a);
        self.g.text(Face::Text, 12.0, r.x + r.w + 12.0, y + 4.5, white(0.7), &b);
    }

    fn transport(&mut self, st: &State, cx: f32, cy: f32, big: f32, gap: f32) {
        if self.icon_button(SHUFFLE, 17.0, cx - gap * 2.0, cy, st.shuffle) {
            self.send(Cmd::Shuffle);
        }
        if self.icon_button(BACK, 19.0, cx - gap, cy, false) {
            self.send(Cmd::Prev);
        }
        let b = rect(cx - big / 2.0, cy - big / 2.0, big, big);
        let hot = self.hot(b);
        self.name(1, b, if st.playing { "Pause" } else { "Play" });
        self.g.fill(b.pad(if hot { 1.0 } else { 0.0 }), big, white(0.96));
        let ink = [0.07, 0.05, 0.12, 1.0];
        if st.playing {
            let (bw, bh) = (big * 0.11, big * 0.36);
            self.g.fill(rect(cx - bw * 1.6, cy - bh / 2.0, bw, bh), 1.5, ink);
            self.g.fill(rect(cx + bw * 0.6, cy - bh / 2.0, bw, bh), 1.5, ink);
        } else {
            self.g.play_mark(rect(cx - big * 0.13, cy - big * 0.19, big * 0.34, big * 0.38), ink);
        }
        if hot && self.click {
            if st.now.is_some() { self.send(Cmd::Toggle) } else { self.start_any(st) }
        }
        if self.icon_button(FWD, 19.0, cx + gap, cy, false) {
            self.send(Cmd::Next);
        }
        let code = if st.repeat == Repeat::One { REPEAT1 } else { REPEAT };
        if self.icon_button(code, 17.0, cx + gap * 2.0, cy, st.repeat != Repeat::Off) {
            self.send(Cmd::Repeat);
        }
    }

    fn volume(&mut self, st: &State, x: f32, y: f32, w: f32) {
        if self.icon_button(if st.set.volume > 0.0 { VOL } else { MUTE }, 17.0, x, y, false) {
            if st.set.volume > 0.0 {
                self.muted = st.set.volume;
            }
            self.send(Cmd::Volume(if st.set.volume > 0.0 { 0.0 } else { self.muted }));
        }
        let r = rect(x + 24.0, y - 2.0, w - 24.0, 4.0);
        self.tell(3, r.pad(8.0), format!("{} {}%", tr(self.lang, "Volume"), (st.set.volume * 100.0).round()));
        if self.slider(r, st.set.volume).is_some() {
            self.drag = Drag::Volume;
        }
        if self.drag == Drag::Volume {
            self.send(Cmd::Volume(((self.mouse.0 - r.x) / r.w).clamp(0.0, 1.0)));
        }
    }

    /// The song's spectrum, quietly behind whatever is drawn on `r` next.
    fn visual(&mut self, kind: usize, r: Rect, inset: f32) {
        let (left, wide, foot, tall) = (r.x + inset, r.w - inset * 2.0, r.y + r.h - 2.0, r.h - 14.0);
        let bands = self.bands;
        // The level anywhere between two bands.
        let at = |x: f32| {
            let x = x.clamp(0.0, 1.0) * (BANDS - 1) as f32;
            let (i, f) = (x as usize, x.fract());
            let f = f * f * (3.0 - 2.0 * f);
            bands[i] + (bands[(i + 1).min(BANDS - 1)] - bands[i]) * f
        };
        let p = self.palette;
        let main = self.accent(1.0);
        // Blend from the album's first colour to its last, kept bright enough to see.
        let tint = |x: f32, a: f32| {
            let f = |k: usize| main[k] + ((p[2][k] * 0.6 + 0.4) - main[k]) * x;
            [f(0), f(1), f(2), a]
        };
        match kind {
            0 => {
                let step = wide / BANDS as f32;
                for i in 0..BANDS {
                    let (x, f) = (left + i as f32 * step, i as f32 / BANDS as f32);
                    let (v, cap) = (bands[i] * tall, self.caps[i].0 * tall);
                    if v > 0.5 {
                        self.g.fill(rect(x, foot - v, step - 3.0, v), 3.0, tint(f, 0.20));
                    }
                    if cap > 1.0 {
                        self.g.fill(rect(x, foot - cap - 4.0, step - 3.0, 2.0), 1.0, tint(f, 0.6));
                    }
                }
            }
            1 => {
                // Columns of two whole pixels, so that no seams show.
                let px = 2.0 / self.g.scale;
                let (from, n) = ((left / px).round() * px, (wide / px) as usize);
                let y = |i: usize| {
                    let x = i as f32 / n as f32;
                    // Runs out at both ends, clear of the round corners.
                    foot - at(x) * tall * 0.92 * (x * 14.0).min(1.0) * ((1.0 - x) * 14.0).min(1.0) - 1.0
                };
                for i in 0..n {
                    let (x, f) = (from + i as f32 * px, i as f32 / n as f32);
                    let (a, b) = (y(i), y(i + 1));
                    self.g.fill(rect(x, a.min(b), px, foot - a.min(b)), 0.0, tint(f, 0.14));
                    self.g.fill(rect(x, a.min(b) - 0.8, px, (a - b).abs() + 1.6), 0.0, tint(f, 0.7));
                }
            }
            2 => {
                // Bass in the middle, treble towards both ends.
                let n = (wide / 9.0) as usize;
                for i in 0..n {
                    let x = (i as f32 + 0.5) / n as f32;
                    let far = (x - 0.5).abs() * 2.0;
                    let v = 3.0 + at(far * 0.92) * (tall - 8.0) * (1.0 - 0.35 * far);
                    self.g.fill(rect(left + x * wide - 2.0, r.y + (r.h - v) / 2.0, 4.0, v), 2.0, tint(far, 0.10 + 0.28 * (v / 24.0).min(1.0)));
                }
            }
            3 => {
                let (n, rows) = ((wide / 11.0) as usize, 7);
                let gap = (r.h - 16.0) / rows as f32;
                for i in 0..n {
                    let x = (i as f32 + 0.5) / n as f32;
                    let v = at(x) * rows as f32;
                    for k in 0..rows {
                        let on = (v - k as f32).clamp(0.0, 1.0);
                        let d = 3.0 + 2.0 * on;
                        let y = r.y + r.h - 9.0 - (k as f32 + 0.5) * gap;
                        self.g.fill(rect(left + x * wide - d / 2.0, y - d / 2.0 + 1.0, d, d), d / 2.0, tint(k as f32 / rows as f32, 0.05 + 0.45 * on));
                    }
                }
            }
            4 => {
                self.g.clip(Some(r.pad(-1.5)));
                let t = self.t.elapsed().as_secs_f32();
                for i in 0..6 {
                    let f = i as f32 / 5.0;
                    let v = bands[i * 5..i * 5 + 5].iter().copied().fold(0.0, f32::max);
                    let c = p[i % 3];
                    let size = 34.0 + r.h.min(78.0) * 1.1 * v;
                    let room = (r.w - size * 2.0 - 16.0).max(0.0);
                    let x = r.x + 8.0 + size + room * f + 14.0 * (t * 0.9 + f * 9.0).sin() * (f * (1.0 - f) * 4.0);
                    // A round light, brightest in the middle, half sunk below the bar.
                    self.g.shadow(rect(x - size / 2.0, foot + 6.0 - size / 2.0, size, size), size / 2.0, size / 2.0, [c[0] * 0.85 + 0.15, c[1] * 0.85 + 0.15, c[2] * 0.85 + 0.15, 0.16 + 0.6 * v]);
                }
                self.g.clip(None);
            }
            _ => {}
        }
    }

    /// The cover, somewhere between its place in the player bar and the large one, with an arrow to change which.
    fn grown(&mut self, st: &State, uri: &str, small: Rect, large: Rect) {
        let t = self.big;
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let r = rect(mix(small.x, large.x), mix(small.y, large.y), mix(small.w, large.w), mix(small.h, large.h));
        if t > 0.0 {
            self.g.shadow(rect(r.x, r.y + 6.0, r.w, r.h), 14.0, 20.0, [0.0, 0.0, 0.0, 0.4 * t]);
        }
        self.g.cover(r, 14.0, 1.0);
        if !self.hot(r) {
            return;
        }
        let on = st.set.big;
        let d = mix(24.0, 32.0);
        let b = rect(r.x + r.w - d - mix(3.0, 8.0), r.y + mix(3.0, 8.0), d, d);
        let hot = self.hot(b);
        self.g.fill(b, d / 2.0, [0.05, 0.05, 0.08, if hot { 0.95 } else { 0.72 }]);
        self.g.icon(if on { DOWN } else { UP }, mix(15.0, 19.0), b.x + d / 2.0, b.y + d / 2.0, white(if hot { 1.0 } else { 0.9 }));
        if hot {
            self.name(7, b, if on { "Smaller cover" } else { "Bigger cover" });
            if self.click {
                self.send(Cmd::Big(!on));
                self.click = false;
            }
            return;
        }
        self.offer(r, uri);
        self.name(4, r, "Open player");
        if self.click {
            self.go(View::Player);
            self.click = false;
        }
    }

    fn bar(&mut self, st: &State, r: Rect, large: Rect) {
        self.glass(r, 26.0, 0.58);
        self.visual(st.set.visual, r, 20.0);
        let cy = r.y + r.h / 2.0;
        let art = rect(r.x + 11.0, r.y + 11.0, r.h - 22.0, r.h - 22.0);
        let mid = r.x + r.w * 0.5;
        let half = (r.w * 0.19).clamp(130.0, 250.0);
        let left = mid - half - art.x - art.w - 24.0;
        if let Some((uri, m)) = &st.now {
            self.grown(st, uri, art, large);
            // The words move up to where the cover was.
            let gone = (art.w + 6.0) * self.big;
            let art = rect(art.x - gone, art.y, art.w, art.h);
            let left = left - 38.0 + gone;
            self.g.fit(Face::Bold, 14.5, art.x + art.w + 14.0, cy - 3.0, left, white(1.0), &m.name);
            let went = self.credits(st, m, 12.5, art.x + art.w + 14.0, cy + 16.0, left, 0.62);
            let tw = self.g.width(Face::Bold, 14.5, &m.name).max(self.g.width(Face::Text, 12.5, &m.artist)).min(left);
            let open = rect(art.x + art.w + 2.0, art.y, 12.0 + tw, art.h);
            self.heart(st, uri, open.x + open.w + 21.0, cy);
            self.offer(open, uri);
            // Not while on an artist's name, which leads elsewhere.
            if self.mouse.1 < cy + 4.0 || m.artists.is_empty() {
                self.name(4, open, "Open player");
            }
            if !went && self.hot(open) && self.click {
                self.go(View::Player);
                self.click = false;
            }
        }
        self.transport(st, mid, r.y + 28.0, 38.0, 46.0);
        self.seek_bar(st, mid - half, r.y + 60.0, half * 2.0);
        let rx = r.x + r.w - 26.0;
        if self.icon_button(MAX, 17.0, rx, cy, false) {
            self.go(View::Cinema);
        }
        if self.icon_button(MIC, 17.0, rx - 34.0, cy, false) {
            self.go(View::Player);
        }
        let room = rx - 68.0 - (mid + half + 16.0);
        if room > 10.0 && self.icon_button(LIST, 17.0, rx - 68.0, cy, self.queue) {
            self.queue = !self.queue;
        }
        if room > 44.0 && self.icon_button(PIP, 17.0, rx - 102.0, cy, false) {
            self.mini = true;
        }
        if room > 154.0 && self.icon_button(BLEND, 17.0, rx - 136.0, cy, st.set.crossfade) {
            self.send(Cmd::Crossfade);
        }
        let used = if room > 154.0 { 84.0 } else { 50.0 };
        if room > used + 70.0 {
            let w = (room - used).min(110.0);
            self.volume(st, rx - used - 78.0 - w, cy, w - 4.0);
        }
        // Nothing else claimed the pointer: empty space changes the visualizer.
        if !self.pointer && self.drag == Drag::None && self.hot(r) {
            let n = st.set.visual;
            let here = rect(self.mouse.0, r.y + 2.0, 0.0, r.h);
            self.tip = Some((5, here, format!("{}: {}  ·  {}", tr(self.lang, "Visualizer"), tr(self.lang, VISUALS[n]), tr(self.lang, "click to change"))));
            if self.click {
                self.send(Cmd::Visual((n + 1) % VISUALS.len()));
                self.click = false;
            }
        }
    }

    fn player(&mut self, st: &State, w: f32, h: f32) {
        if self.icon_button(DOWN, 21.0, 40.0, 36.0, false) {
            self.go(View::Library);
        }
        self.g.fit(Face::Text, 13.5, 66.0, 41.0, w * 0.35, white(0.65), &self.title(st));
        if self.icon_button(MAX, 18.0, w - 40.0, 36.0, false) {
            self.go(View::Cinema);
        }
        if self.icon_button(PIP, 18.0, w - 78.0, 36.0, false) {
            self.mini = true;
        }
        let art = (w * 0.33).min(h - 330.0).clamp(150.0, 520.0);
        let lx = (w * 0.05).max(28.0);
        let cw = art.max(290.0);
        let ty = ((h - art - 210.0) / 2.0).max(64.0);
        let x = lx + (cw - art) / 2.0;
        let c = rect(x, ty, art, art);
        let p = self.palette[0];
        self.g.shadow(c, 26.0, 46.0, [p[0], p[1], p[2], 0.22 + 0.3 * self.bass]);
        self.g.shadow(rect(c.x, c.y + 14.0, c.w, c.h), 22.0, 26.0, [0.0, 0.0, 0.0, 0.4]);
        self.g.cover(c, 20.0, 1.0);
        let Some((uri, m)) = &st.now else {
            self.g.text(Face::Text, 15.0, lx, ty + art + 44.0, white(0.7), tr(self.lang, "Nothing playing yet"));
            return;
        };
        let y = ty + art;
        self.g.fit(Face::Bold, 26.0, lx, y + 46.0, cw - 42.0, white(1.0), &m.name);
        self.heart(st, uri, lx + cw - 16.0, y + 38.0);
        if self.credits(st, m, 15.0, lx, y + 70.0, cw - 42.0, 0.66) {
            return;
        }
        self.seek_bar(st, lx - 6.0, y + 102.0, cw + 12.0);
        self.transport(st, lx + cw / 2.0, y + 146.0, 48.0, 58.0);
        self.volume(st, lx + 12.0, y + 196.0, cw * 0.5);
        if self.icon_button(BLEND, 17.0, lx + cw - 54.0, y + 196.0, st.set.crossfade) {
            self.send(Cmd::Crossfade);
        }
        if self.icon_button(LIST, 18.0, lx + cw - 16.0, y + 196.0, self.queue) {
            self.queue = !self.queue;
        }
        let lyx = lx + cw + w * 0.05;
        if self.queue {
            let pw = (w - lyx - w * 0.04).min(460.0);
            let r = rect(lyx + (w - lyx - w * 0.04 - pw) / 2.0, 70.0, pw, h - 110.0);
            self.glass(r, 22.0, 0.42);
            return self.up_next(st, r);
        }
        self.lyrics(st, rect(lyx, 56.0, w - lyx - w * 0.04, h - 90.0), 32.0, 0.5, true);
    }

    /// Break a line into rows of (byte start, byte end) no wider than `max`.
    fn wrap(&mut self, face: Face, size: f32, l: &Line, max: f32) -> Vec<(usize, usize)> {
        let mut rows: Vec<(usize, usize)> = vec![];
        for &(_, a, b) in &l.words {
            match rows.last().copied() {
                Some((s, _)) if self.g.width(face, size, &l.text[s..b]) <= max => rows.last_mut().unwrap().1 = b,
                _ => rows.push((a, b)),
            }
        }
        rows
    }

    /// Draw one wrapped line with words lighting up as they are sung.
    fn sung(&mut self, l: &Line, rows: &[(usize, usize)], size: f32, zoom: f32, area: Rect, y: f32, align: f32, dim: f32, live: bool) {
        let leading = size * 1.22 * zoom;
        let glow = self.accent(0.9);
        let mut wi = 0;
        for (ri, &(a, b)) in rows.iter().enumerate() {
            let rw = self.g.width(Face::Bold, size, &l.text[a..b]) * zoom;
            let mut x = area.x + (area.w - rw) * align;
            let base = y + ri as f32 * leading;
            for (i, ch) in l.text[a..b].char_indices() {
                let at = a + i;
                while wi + 1 < l.words.len() && l.words[wi + 1].1 <= at {
                    wi += 1;
                }
                let (t0, wa, wb) = l.words[wi];
                let t1 = l.words.get(wi + 1).map_or(l.end, |w| w.0).max(t0 + 80) as f32;
                let into = (at.saturating_sub(wa)) as f32 / (wb - wa).max(1) as f32;
                let start = t0 as f32 + (t1 - t0 as f32) * into * 0.85;
                let lit = if live { ((self.pos - start) / 170.0).clamp(0.0, 1.0) } else { 0.0 };
                let after = ((self.pos - start) / 1000.0).max(0.0);
                let hop = if live { (lit * std::f32::consts::PI).sin() * size * 0.05 + lit * size * 0.02 } else { 0.0 };
                let gc = (lit > 0.0).then(|| [glow[0], glow[1], glow[2], lit * (0.45 + 0.55 * (-after * 1.6).exp())]);
                x += self.g.lyric(Face::Bold, size, zoom, x, base - hop, white(dim + (1.0 - dim) * lit), gc, ch);
            }
        }
    }

    fn lyrics(&mut self, st: &State, area: Rect, size: f32, align: f32, clickable: bool) {
        if st.lyrics.is_empty() {
            let t = if st.now.is_some() { tr(self.lang, "No synced lyrics for this song") } else { "" };
            let tw = self.g.width(Face::Text, 16.0, t);
            self.g.text(Face::Text, 16.0, area.x + (area.w - tw) * align, area.y + area.h / 2.0, white(0.5), t);
            return;
        }
        self.g.clip(Some(rect(area.x - 40.0, area.y, area.w + 80.0, area.h)));
        let cur = self.line.round().max(0.0) as usize;
        let from = cur.saturating_sub(7);
        let shown: Vec<(usize, Vec<(usize, usize)>)> = (from..(cur + 9).min(st.lyrics.len()))
            .map(|i| (i, self.wrap(Face::Bold, size, &st.lyrics[i], area.w / 1.08)))
            .collect();
        let tall = |r: usize| r as f32 * size * 1.22 + size * 0.85;
        // Height above the (fractional) current line, so scrolling is continuous over wrapped lines.
        let lead: f32 = shown.iter().map(|(i, r)| tall(r.len()) * (self.line - *i as f32).clamp(0.0, 1.0)).sum();
        let mut y = area.y + area.h * 0.44 - lead;
        for (i, rows) in shown {
            let l = &st.lyrics[i];
            let hh = tall(rows.len());
            let near = (1.0 - (i as f32 - self.line).abs()).clamp(0.0, 1.0);
            let edge = ((y - area.y + hh * 0.5).min(area.y + area.h - y) / (area.h * 0.28)).clamp(0.0, 1.0);
            let r = rect(area.x, y - size * 1.1, area.w, hh);
            let hot = clickable && area.has(self.mouse) && self.hot(r);
            let keep = self.g.fade;
            self.g.fade *= edge * edge;
            let live = l.start as f32 <= self.pos + 120.0 && near > 0.02;
            let dim = 0.30 + 0.12 * near + if hot { 0.25 } else { 0.0 };
            if live && near < 1.0 {
                self.g.fade *= 0.45 + 0.55 * near;
            }
            self.sung(l, &rows, size, 1.0 + 0.07 * near, area, y, align, dim, live);
            self.g.fade = keep;
            if hot && self.click {
                self.send(Cmd::Seek(l.start));
            }
            y += hh;
        }
        self.g.clip(None);
    }

    fn cinema(&mut self, st: &State, w: f32, h: f32, sc: &mut Scene) {
        let big = (h * 0.062).clamp(34.0, 84.0);
        let empty = Default::default();
        let m = st.now.as_ref().map_or(&empty, |n| &n.1);
        let cur = st.lyrics.iter().rev().find(|l| l.start as f32 <= self.pos + 120.0);
        let pulse = 1.0 + 0.035 * self.bass;
        match self.scene {
            0 => self.lyrics(st, rect(w * 0.1, h * 0.06, w * 0.8, h * 0.84), big, 0.5, false),
            1 => {
                let r = rect(h * 0.04, h * 0.04, (h * 0.70).min(w * 0.44), h * 0.92);
                self.g.shadow(r, 24.0, 30.0, [0.0, 0.0, 0.0, 0.45]);
                self.g.cover(r, 24.0, 1.0);
                let x = r.x + r.w + w * 0.05;
                let area = rect(x, 0.0, w - x - w * 0.05, h);
                let c = self.accent(1.0);
                self.g.fill(rect(x, h * 0.15, 68.0, 4.0), 2.0, c);
                if let Some(l) = cur {
                    let rows = self.wrap(Face::Bold, big, l, area.w);
                    let y = h * 0.44 - (rows.len() as f32 - 1.0) * big * 0.6;
                    self.sung(l, &rows, big, 1.0, area, y, 0.0, 0.32, true);
                    let end = y + rows.len() as f32 * big * 1.22;
                    if let Some(n) = st.lyrics.iter().find(|n| n.start > l.start) {
                        self.g.fit(Face::Text, 20.0, x, end, area.w, white(0.55), &n.text);
                    }
                }
                self.g.fill(rect(x, h * 0.74, area.w, 1.0), 0.0, white(0.25));
                self.g.fit(Face::Bold, 24.0, x, h * 0.74 + 42.0, area.w, white(1.0), &m.name);
                self.g.fit(Face::Text, 16.0, x, h * 0.74 + 68.0, area.w, white(0.65), &m.artist);
            }
            2 | 4 => {
                if self.scene == 4 {
                    sc.mode = 2;
                }
                if let Some(l) = cur {
                    let size = big * 1.45;
                    let area = rect(w * 0.1, 0.0, w * 0.8, h);
                    let rows = self.wrap(Face::Bold, size, l, area.w);
                    let y = h * 0.53 - (rows.len() as f32 - 1.0) * size * 0.61;
                    let gone = ((self.pos - l.end as f32 - 1200.0) / 700.0).clamp(0.0, 1.0);
                    let keep = self.g.fade;
                    self.g.fade *= 1.0 - gone;
                    self.sung(l, &rows, size, 1.0, area, y, 0.5, 0.28, true);
                    self.g.fade = keep;
                }
            }
            3 => {
                let r = h * 0.19;
                (sc.mode, sc.radius, sc.center) = (1, r * pulse, (w / 2.0, h * 0.43));
                let d = r * pulse;
                self.g.cover(rect(w / 2.0 - d, h * 0.43 - d, d * 2.0, d * 2.0), d, 1.0);
                if let Some(l) = cur {
                    let area = rect(w * 0.08, 0.0, w * 0.84, h);
                    let rows = self.wrap(Face::Bold, big * 0.8, l, area.w);
                    self.sung(l, &rows, big * 0.8, 1.0, area, h * 0.84, 0.5, 0.35, true);
                }
            }
            5 => {
                let t = clock(self.pos);
                let size = h * 0.34;
                let tw = self.g.width(Face::Bold, size, &t);
                let mut x = (w - tw) / 2.0;
                for ch in t.chars() {
                    x += self.g.lyric(Face::Bold, size, 1.0, x, h * 0.56, white(0.94), None, ch);
                }
                let (bw, gap) = (w * 0.6 / BANDS as f32, 0.55);
                for i in 0..BANDS {
                    let v = 4.0 + self.bands[i] * h * 0.16;
                    let c = self.accent(0.85);
                    self.g.fill(rect(w * 0.2 + i as f32 * bw, h * 0.80 - v, bw * gap, v), bw * gap / 2.0, c);
                }
            }
            6 => {
                sc.mode = if self.g.has_cover { 7 } else { 0 };
                // A drifting wall made of pieces of the cover.
                let t = h / 4.2;
                let drift = (sc.time * 9.0) % (t * 2.0);
                for row in 0..6 {
                    for col in -2..(w / t) as i32 + 3 {
                        let odd = if row % 2 == 0 { drift } else { -drift };
                        let r = rect(col as f32 * t + odd + 5.0, row as f32 * t - t * 0.4 + 5.0, t - 10.0, t - 10.0);
                        let (a, b) = ((col * 7 + row * 3).rem_euclid(4), (col * 3 + row * 5).rem_euclid(4));
                        let beat = self.bands[(a * 4 + b) as usize];
                        self.g.crop(r, 14.0, 0.16 + 0.34 * beat, (a as f32 * 0.25, b as f32 * 0.25), 0.25);
                    }
                }
                let s = h * 0.46 * pulse;
                let r = rect((w - s) / 2.0, h * 0.40 - s / 2.0, s, s);
                self.g.shadow(rect(r.x, r.y + 16.0, s, s), 26.0, 60.0, [0.0, 0.0, 0.0, 0.75]);
                self.g.cover(r, 22.0, 1.0);
                self.g.shadow(rect(w * 0.12, h * 0.71, w * 0.76, h * 0.17), 40.0, 70.0, [0.0, 0.0, 0.0, 0.6]);
                self.single(cur, big * 0.8, w, h * 0.79);
                let tw = self.g.width(Face::Text, 16.0, &m.name).min(w * 0.6);
                self.g.fit(Face::Text, 16.0, (w - tw) / 2.0, h * 0.93, w * 0.6 + 1.0, white(0.7), &m.name);
            }
            7 => {
                sc.mode = if self.g.has_cover { 6 } else { 0 };
                self.g.fill(rect(0.0, 0.0, w, h * 0.07), 0.0, [0.0, 0.0, 0.0, 1.0]);
                self.g.fill(rect(0.0, h * 0.93, w, h * 0.07), 0.0, [0.0, 0.0, 0.0, 1.0]);
                self.single(cur, big * 0.85, w, h * 0.80);
            }
            8 => {
                sc.mode = 3;
                let s = h * 0.36 * pulse;
                let r = rect((w - s) / 2.0, h * 0.30 - s / 2.0, s, s);
                let c = self.accent(0.25 + 0.4 * self.bass);
                self.g.shadow(r, 20.0, 70.0, c);
                self.g.cover(r, 10.0, 1.0);
                self.single(cur, big * 0.95, w, h * 0.62);
                // The crowd bounces with the low end.
                let ink = [0.012, 0.01, 0.022, 1.0];
                let n = (w / 46.0) as i32 + 2;
                for row in 0..2 {
                    for i in 0..n {
                        let k = (i as f32 * 12.99 + row as f32 * 4.1).sin();
                        let head = 38.0 + 9.0 * k;
                        let hop = self.bass * 20.0 * (0.5 + 0.5 * (sc.time * 7.0 + k * 9.0).sin());
                        let (cx, y) = (i as f32 * 46.0 + row as f32 * 23.0 + 8.0 * k, h * 0.86 + row as f32 * 34.0 - hop + 14.0 * k);
                        self.g.fill(rect(cx - head / 2.0, y, head, head * 1.15), head / 2.0, ink);
                        self.g.fill(rect(cx - head * 0.95, y + head * 0.95, head * 1.9, h), head * 0.7, ink);
                    }
                }
            }
            9 => {
                sc.mode = if self.g.has_cover { 7 } else { 0 };
                for i in 0..st.lyrics.len() {
                    let d = i as f32 - self.line;
                    if d.abs() > 2.4 {
                        continue;
                    }
                    let near = (1.0 - d.abs()).max(0.0);
                    let cw = w * (0.52 + 0.12 * near);
                    let l = &st.lyrics[i];
                    let size = big * 0.72;
                    let rows = self.wrap(Face::Bold, size, l, cw - 90.0);
                    let hh = rows.len() as f32 * size * 1.22 + 54.0;
                    let y = h * 0.45 + d * h * 0.215;
                    let keep = self.g.fade;
                    self.g.fade *= (1.25 - d.abs() * 0.5).clamp(0.0, 1.0);
                    let r = rect((w - cw) / 2.0 + d * 26.0, y - hh / 2.0, cw, hh);
                    self.g.shadow(rect(r.x, r.y + 10.0, r.w, r.h), 26.0, 26.0, [0.0, 0.0, 0.0, 0.3]);
                    self.g.glass(r, 26.0, white(0.07 + 0.10 * near), 0.5 + 0.4 * near);
                    let live = near > 0.4 && l.start as f32 <= self.pos + 120.0;
                    self.sung(l, &rows, size, 1.0, rect(r.x + 40.0, 0.0, cw - 80.0, h), r.y + 27.0 + size * 0.92, 0.5, 0.35 + 0.1 * near, live);
                    self.g.fade = keep;
                }
            }
            10 => {
                sc.mode = 5;
                let size = big * 1.25;
                let tw = self.g.width(Face::Bold, size, &m.name).min(w * 0.8);
                self.g.fit(Face::Bold, size, (w - tw) / 2.0, h * 0.48, w * 0.8 + 1.0, white(0.92), &m.name);
                let tw = self.g.width(Face::Text, 22.0, &m.artist).min(w * 0.8);
                self.g.fit(Face::Text, 22.0, (w - tw) / 2.0, h * 0.48 + 44.0, w * 0.8 + 1.0, white(0.6), &m.artist);
                self.single(cur, big * 0.55, w, h * 0.78);
            }
            11 => {
                let s = (h * 0.74).min(w * 0.46);
                let r = rect(w * 0.05, (h - s) / 2.0, s, s);
                let c = self.accent(0.12 + 0.3 * self.bass);
                self.g.shadow(r, s, 60.0, c);
                self.g.shadow(rect(r.x, r.y + 14.0, s, s), s, 30.0, [0.0, 0.0, 0.0, 0.5]);
                self.g.disc(r, self.pos / 1000.0 * std::f32::consts::TAU * 0.3);
                let x = r.x + s + w * 0.05;
                self.g.fit(Face::Bold, 26.0, x, h * 0.17, w * 0.95 - x, white(1.0), &m.name);
                self.g.fit(Face::Text, 16.0, x, h * 0.17 + 28.0, w * 0.95 - x, white(0.62), &m.artist);
                self.lyrics(st, rect(x, h * 0.27, w * 0.95 - x, h * 0.62), big * 0.72, 0.0, false);
            }
            12 => {
                sc.mode = 4;
                if let Some(l) = cur {
                    let size = big * 1.2;
                    let life = (l.end.max(l.start + 600) - l.start) as f32;
                    let f = ((self.pos - l.start as f32) / life).max(0.0);
                    let zoom = 0.45 + 0.55 * (1.0 - (-f * 5.0).exp()) + 0.12 * f;
                    let rows = self.wrap(Face::Bold, size, l, w * 0.72);
                    let keep = self.g.fade;
                    self.g.fade *= (f * 7.0).min(1.0) * (1.0 - ((f - 1.25) / 0.35).clamp(0.0, 1.0));
                    let y = h * 0.52 - (rows.len() as f32 - 1.0) * size * 0.61 * zoom;
                    self.sung(l, &rows, size, zoom, rect(0.0, 0.0, w, h), y, 0.5, 0.35, true);
                    self.g.fade = keep;
                }
            }
            _ => {
                let size = (big * 0.6).max(24.0);
                let (left, wide) = (w * 0.22, w * 0.56);
                let accent = self.palette[0];
                let shown = st.lyrics.iter().rposition(|l| l.start as f32 <= self.pos + 120.0).map_or(0, |i| i + 1);
                let mut y = h * 0.80;
                for i in (0..shown).rev() {
                    let l = &st.lyrics[i];
                    let rows = self.wrap(Face::Bold, size, l, wide * 0.72);
                    let hh = rows.len() as f32 * size * 1.22 + 26.0;
                    let k = 1.0 - (-((self.pos - l.start as f32 + 120.0).max(0.0)) / 110.0).exp();
                    y -= (hh + 12.0) * k;
                    if y < -hh {
                        break;
                    }
                    let tw = rows.iter().map(|r| self.g.width(Face::Bold, size, &l.text[r.0..r.1])).fold(0.0, f32::max);
                    let mine = i % 2 == 1;
                    let x = if mine { left + wide - tw - 44.0 } else { left };
                    let keep = self.g.fade;
                    self.g.fade *= k * ((y + hh * 0.5) / (h * 0.3)).clamp(0.0, 1.0);
                    let c = if mine { [accent[0] * 0.75, accent[1] * 0.75, accent[2] * 0.75, 0.9] } else { [0.16, 0.15, 0.21, 0.88] };
                    self.g.glass(rect(x, y, tw + 44.0, hh), 24.0, c, 0.35);
                    let now = i + 1 == shown;
                    let dim = if now { 0.4 } else { 0.9 };
                    self.sung(l, &rows, size, 1.0, rect(x + 22.0, 0.0, tw, h), y + 13.0 + size * 0.92, 0.0, dim, now);
                    self.g.fade = keep;
                }
                if shown < st.lyrics.len() {
                    let mine = shown % 2 == 1;
                    let x = if mine { left + wide - 76.0 } else { left };
                    self.g.glass(rect(x, h * 0.80, 76.0, 40.0), 20.0, [0.16, 0.15, 0.21, 0.88], 0.3);
                    for d in 0..3 {
                        let b = (sc.time * 5.0 - d as f32 * 0.9).sin().max(0.0);
                        self.g.fill(rect(x + 20.0 + d as f32 * 14.0, h * 0.80 + 16.0 - 5.0 * b, 8.0, 8.0), 4.0, white(0.45 + 0.5 * b));
                    }
                }
            }
        }
        if !matches!(self.scene, 1 | 6 | 11) {
            let a = rect(28.0, h - 84.0, 52.0, 52.0);
            self.g.cover(a, 12.0, 1.0);
            self.g.fit(Face::Bold, 16.0, 94.0, h - 62.0, w * 0.35, white(0.95), &m.name);
            self.g.fit(Face::Text, 13.5, 94.0, h - 42.0, w * 0.35, white(0.62), &m.artist);
        }
        if m.ms > 0 {
            let c = self.accent(0.9);
            self.g.fill(rect(0.0, h - 4.0, w * (self.pos / m.ms as f32).min(1.0), 4.0), 0.0, c);
        }
        let idle = self.touched.elapsed().as_secs_f32();
        let vis = 1.0 - ((idle - 2.0) / 0.6).clamp(0.0, 1.0);
        if vis > 0.0 {
            let keep = self.g.fade;
            self.g.fade *= vis;
            let label = format!("{} / {}  ·  {}", self.scene + 1, SCENES.len(), SCENES[self.scene]);
            let lw = self.g.width(Face::Text, 13.5, &label);
            let r = rect(w - lw - 158.0, h - 84.0, lw + 130.0, 52.0);
            self.glass(r, 26.0, 0.6);
            if self.icon_button(SPARK, 18.0, r.x + 28.0, r.y + 26.0, false) {
                self.scene = (self.scene + 1) % SCENES.len();
                self.enter = 0.0;
            }
            self.g.text(Face::Text, 13.5, r.x + 54.0, r.y + 31.0, white(0.9), &label);
            if self.icon_button(MIN, 18.0, r.x + r.w - 30.0, r.y + 26.0, false) {
                self.go(View::Player);
            }
            self.g.fade = keep;
        }
    }

    /// One centred lyric line, fading out once it has been sung.
    fn single(&mut self, l: Option<&Line>, size: f32, w: f32, y: f32) {
        let Some(l) = l else { return };
        let rows = self.wrap(Face::Bold, size, l, w * 0.84);
        let keep = self.g.fade;
        self.g.fade *= 1.0 - ((self.pos - l.end as f32 - 1500.0) / 700.0).clamp(0.0, 1.0);
        self.sung(l, &rows, size, 1.0, rect(w * 0.08, 0.0, w * 0.84, 0.0), y - (rows.len() as f32 - 1.0) * size * 0.61, 0.5, 0.35, true);
        self.g.fade = keep;
    }

    fn mini_player(&mut self, st: &State, w: f32, h: f32) {
        let r = rect(12.0, 12.0, h - 24.0, h - 24.0);
        self.g.cover(r, 16.0, 1.0);
        let x = r.x + r.w + 16.0;
        self.visual(st.set.visual, rect(x - 12.0, 0.0, w - x + 12.0, h), 8.0);
        let empty = Default::default();
        let m = st.now.as_ref().map_or(&empty, |n| &n.1);
        self.g.fit(Face::Bold, 14.5, x, 30.0, w - x - 50.0, white(1.0), &m.name);
        self.g.fit(Face::Text, 12.5, x, 47.0, w - x - 50.0, white(0.65), &m.artist);
        let mid = x + (w - x - 14.0) / 2.0;
        if self.icon_button(BACK, 17.0, mid - 48.0, 70.0, false) {
            self.send(Cmd::Prev);
        }
        let b = rect(mid - 16.0, 54.0, 32.0, 32.0);
        let hot = self.hot(b);
        self.name(1, b, if st.playing { "Pause" } else { "Play" });
        self.g.fill(b, 16.0, white(if hot { 1.0 } else { 0.92 }));
        let ink = [0.07, 0.05, 0.12, 1.0];
        if st.playing {
            self.g.fill(rect(mid - 5.5, 64.0, 3.8, 12.0), 1.2, ink);
            self.g.fill(rect(mid + 1.7, 64.0, 3.8, 12.0), 1.2, ink);
        } else {
            self.g.play_mark(rect(mid - 4.0, 63.5, 11.0, 13.0), ink);
        }
        if hot && self.click {
            if st.now.is_some() { self.send(Cmd::Toggle) } else { self.start_any(st) }
        }
        if self.icon_button(FWD, 17.0, mid + 48.0, 70.0, false) {
            self.send(Cmd::Next);
        }
        self.seek_bar(st, x - 12.0, 98.0, w - x + 8.0);
        if self.icon_button(MAX, 15.0, w - 24.0, 24.0, false) {
            self.mini = false;
        }
        self.grab = self.click && !self.pointer;
    }

    /// A pill button; returns (next x, clicked).
    fn chip(&mut self, x: f32, y: f32, label: &str, on: bool) -> (f32, bool) {
        let tw = self.g.width(Face::Text, 13.5, label);
        let r = rect(x, y, tw + 30.0, 32.0);
        let hot = self.hot(r);
        let ink = if on { [0.05, 0.04, 0.09, 1.0] } else { white(0.92) };
        if on {
            let c = self.accent(1.0);
            self.g.fill(r, 16.0, c);
        } else {
            self.g.fill(r, 16.0, white(if hot { 0.18 } else { 0.10 }));
        }
        self.g.text(Face::Text, 13.5, x + 15.0, y + 21.0, ink, label);
        (x + r.w + 8.0, hot && self.click)
    }

    /// Scrolls the panel; returns the y of its first line.
    fn scrolled(&mut self, main: Rect, tall: f32) -> f32 {
        if main.has(self.mouse) && !self.modal && !self.covered() {
            self.scroll_to -= self.wheel;
        }
        self.reach = (tall + 20.0 - main.h).max(0.0);
        self.scroll_to = self.scroll_to.clamp(0.0, self.reach);
        main.y - self.scroll
    }

    /// Shown while there is a newer version: one click fetches it and restarts.
    fn update_pill(&mut self, st: &State, r: Rect) {
        let ready = matches!(st.update, Update::Ready(_));
        let hot = ready && self.hot(r);
        let c = self.accent(if hot { 1.0 } else { 0.9 });
        let (label, ink) = match &st.update {
            Update::Ready(v) => (format!("{} · {}", tr(self.lang, "Update now"), v.version), [0.05, 0.04, 0.09, 1.0]),
            Update::Getting(p) => (format!("{} {p}%", tr(self.lang, "Updating…")), white(0.95)),
            Update::None => return,
        };
        if let Update::Getting(p) = st.update {
            self.g.fill(r, 19.0, white(0.10));
            self.g.fill(rect(r.x, r.y, r.h.max(r.w * p as f32 / 100.0), r.h), 19.0, [c[0], c[1], c[2], 0.35]);
        } else {
            self.g.fill(r, 19.0, c);
        }
        let w = self.g.width(Face::Bold, 13.5, &label);
        self.g.text(Face::Bold, 13.5, r.x + (r.w - w) / 2.0, r.y + 24.0, ink, &label);
        if hot && self.click {
            self.click = false;
            self.send(Cmd::Update);
        }
    }

    fn card(&mut self, x: f32, y: f32, w: f32, h: f32, title: &'static str) {
        self.g.glass(rect(x, y, w, h), 20.0, [GLASS[0], GLASS[1], GLASS[2], 0.45], 0.3);
        self.g.text(Face::Bold, 16.0, x + 22.0, y + 33.0, white(0.96), tr(self.lang, title));
    }

    fn settings(&mut self, st: &State, main: Rect) {
        let (x, w, l) = (main.x, main.w, self.lang);
        let mut y = self.scrolled(main, 1224.0);
        self.g.text(Face::Bold, 40.0, x + 8.0, y + 60.0, white(1.0), tr(l, "Settings"));
        y += 88.0;

        self.card(x, y, w, 100.0, "Player");
        let (nx, hit) = self.chip(x + 20.0, y + 52.0, tr(l, "Built-in"), !st.set.solo);
        if hit && st.set.solo {
            self.send(Cmd::SoloOn(false));
        }
        let (nx, hit) = self.chip(nx, y + 52.0, tr(l, "Spotify's own player"), st.set.solo);
        if hit {
            (self.pane, self.scroll, self.scroll_to) = (Pane::Setup, 0.0, 0.0);
        }
        let (nx, hit) = self.chip(nx, y + 52.0, tr(l, "Open log folder"), false);
        if hit {
            self.send(Cmd::Folder);
        }
        if update::loose() && self.chip(nx, y + 52.0, tr(l, "Add to desktop"), false).1 {
            self.send(Cmd::Settle);
        }
        let v = concat!("Lowglow ", env!("CARGO_PKG_VERSION"));
        let vw = self.g.width(Face::Text, 12.5, v);
        self.g.text(Face::Text, 12.5, x + w - vw - 22.0, y + 32.0, white(0.5), v);
        y += 114.0;

        self.card(x, y, w, 100.0, "Visualizer");
        let mut cx = x + 20.0;
        for (i, name) in VISUALS.into_iter().enumerate() {
            let (nx, hit) = self.chip(cx, y + 52.0, tr(l, name), st.set.visual == i);
            if hit {
                self.send(Cmd::Visual(i));
            }
            cx = nx;
        }
        y += 114.0;

        self.card(x, y, w, 296.0, "Equalizer");
        let mut cx = x + 20.0;
        for (name, g) in dsp::PRESETS {
            let (nx, hit) = self.chip(cx, y + 50.0, tr(l, name), st.set.eq == g);
            if hit {
                self.send(Cmd::Eq(g));
            }
            cx = nx;
        }
        let (top, tall) = (y + 118.0, 116.0);
        let gap = (w - 60.0) / dsp::EQ as f32;
        self.g.fill(rect(x + 30.0, top + tall / 2.0, w - 60.0, 1.0), 0.0, white(0.10));
        for i in 0..dsp::EQ {
            let cx = x + 30.0 + gap * (i as f32 + 0.5);
            let g = st.set.eq[i];
            let ky = top + tall * (0.5 - g / 24.0);
            let zone = rect(cx - gap.min(44.0) / 2.0, top - 10.0, gap.min(44.0), tall + 20.0);
            if self.hot(zone) && self.click {
                self.drag = Drag::Eq(i);
            }
            if self.drag == Drag::Eq(i) {
                let v = ((0.5 - (self.mouse.1 - top) / tall) * 24.0).clamp(-12.0, 12.0);
                let mut eq = st.set.eq;
                eq[i] = if v.abs() < 0.6 { 0.0 } else { (v * 2.0).round() / 2.0 };
                self.send(Cmd::Eq(eq));
            }
            self.g.fill(rect(cx - 2.0, top, 4.0, tall), 2.0, white(0.16));
            let c = self.accent(0.95);
            let mid = top + tall / 2.0;
            self.g.fill(rect(cx - 2.0, ky.min(mid), 4.0, (ky - mid).abs().max(1.0)), 2.0, c);
            self.g.fill(rect(cx - 8.0, ky - 8.0, 16.0, 16.0), 8.0, white(1.0));
            let hz = dsp::HZ[i];
            let name = if hz >= 1000.0 { format!("{}k", hz / 1000.0) } else { hz.to_string() };
            let tw = self.g.width(Face::Text, 11.5, &name);
            self.g.text(Face::Text, 11.5, cx - tw / 2.0, top + tall + 30.0, white(0.6), &name);
        }
        y += 310.0;

        self.card(x, y, w, 116.0, "Effects");
        let half = (w - 60.0) / 2.0;
        for (k, (name, v, d)) in [("Stereo width", st.set.width / 2.0, Drag::Width), ("Room", st.set.room, Drag::Room)].into_iter().enumerate() {
            let sx = x + 22.0 + k as f32 * (half + 16.0);
            self.g.fit(Face::Text, 13.5, sx, y + 62.0, half - 60.0, white(0.75), tr(l, name));
            let pct = format!("{}%", (v * if k == 0 { 200.0 } else { 100.0 }).round());
            let tw = self.g.width(Face::Text, 13.0, &pct);
            self.g.text(Face::Text, 13.0, sx + half - tw, y + 62.0, white(0.6), &pct);
            let r = rect(sx, y + 84.0, half, 4.0);
            if self.slider(r, v).is_some() {
                self.drag = d;
            }
            if self.drag == d {
                let f = ((self.mouse.0 - r.x) / r.w).clamp(0.0, 1.0);
                let width = if (f - 0.5).abs() < 0.03 { 1.0 } else { f * 2.0 };
                self.send(if k == 0 { Cmd::Fx(width, st.set.room) } else { Cmd::Fx(st.set.width, if f < 0.02 { 0.0 } else { f }) });
            }
        }
        y += 130.0;

        self.card(x, y, w, 100.0, "Sleep timer");
        self.g.icon(MOON, 17.0, x + w - 32.0, y + 28.0, white(0.6));
        if let Sleep::Until(t) = st.sleep {
            let left = clock(t.saturating_duration_since(Instant::now()).as_millis() as f32);
            let tw = self.g.width(Face::Bold, 15.0, &left);
            let c = self.accent(1.0);
            self.g.text(Face::Bold, 15.0, x + w - 52.0 - tw, y + 33.0, c, &left);
        }
        let (mut cx, hit) = self.chip(x + 20.0, y + 52.0, tr(l, "Off"), st.sleep == Sleep::Off);
        if hit {
            self.send(Cmd::Sleep(Sleep::Off));
        }
        for min in [15, 30, 45, 60, 90] {
            let (nx, hit) = self.chip(cx, y + 52.0, &format!("{min} {}", tr(l, "min")), false);
            if hit {
                self.send(Cmd::Sleep(Sleep::Until(Instant::now() + Duration::from_secs(min * 60))));
            }
            cx = nx;
        }
        if self.chip(cx, y + 52.0, tr(l, "End of song"), st.sleep == Sleep::EndOfSong).1 {
            self.send(Cmd::Sleep(Sleep::EndOfSong));
        }
        y += 114.0;

        self.card(x, y, w, 100.0, "Discord status");
        let (cx, hit) = self.chip(x + 20.0, y + 52.0, tr(l, if st.set.discord { "On" } else { "Off" }), st.set.discord);
        if hit {
            self.send(Cmd::Discord(!st.set.discord, st.set.discord_id.clone()));
        }
        let f = rect(cx + 4.0, y + 52.0, (x + w - 20.0 - cx - 4.0).min(420.0), 32.0);
        let hot = self.hot(f);
        self.g.glass(f, 10.0, white(if self.typing_id { 0.16 } else { 0.08 }), 0.25);
        if self.click {
            self.typing_id = hot;
        }
        let end = if st.set.discord_id.is_empty() {
            self.g.fit(Face::Text, 13.0, f.x + 14.0, f.y + 21.0, f.w - 24.0, white(0.45), tr(l, "Paste your Discord application ID"));
            f.x + 12.0
        } else {
            self.g.text(Face::Text, 13.0, f.x + 14.0, f.y + 21.0, white(0.95), &st.set.discord_id)
        };
        if self.typing_id {
            self.g.fill(rect(end + 1.0, f.y + 8.0, 1.5, 16.0), 0.5, white(0.9));
        }
        y += 114.0;

        self.card(x, y, w, 100.0, "Language");
        let mut cx = x + 20.0;
        for (i, name) in LANGS.iter().enumerate() {
            let (nx, hit) = self.chip(cx, y + 52.0, name, i == l);
            if hit {
                self.send(Cmd::Lang(i));
            }
            cx = nx;
        }
    }

    fn year(&mut self, st: &State, main: Rect) {
        let (x, w, l) = (main.x, main.w, self.lang);
        let y = self.scrolled(main, 610.0);
        let Some(d) = &st.year else { return };
        let title = format!("{} · {}", tr(l, "Your year"), d.year);
        self.g.fit(Face::Bold, 40.0, x + 8.0, y + 60.0, w - 16.0, white(1.0), &title);
        let c = self.accent(1.0);
        let r = rect(x, y + 88.0, w, 150.0);
        let p = self.palette;
        self.g.shadow(rect(r.x + 30.0, r.y + 20.0, r.w * 0.4, r.h - 40.0), 60.0, 50.0, [p[0][0], p[0][1], p[0][2], 0.35]);
        self.g.glass(r, 24.0, [GLASS[0], GLASS[1], GLASS[2], 0.45], 0.4);
        let end = self.g.text(Face::Bold, 76.0, x + 28.0, r.y + 86.0, c, &d.minutes.to_string());
        self.g.text(Face::Text, 16.0, x + 30.0, r.y + 118.0, white(0.75), tr(l, "minutes listened"));
        let mut sx = (x + w * 0.55).max(end + 40.0);
        for (n, name) in [(d.songs, "different songs"), (d.artists, "artists")] {
            self.g.text(Face::Bold, 34.0, sx, r.y + 78.0, white(1.0), &n.to_string());
            self.g.fit(Face::Text, 14.0, sx, r.y + 104.0, w * 0.21, white(0.65), tr(l, name));
            sx += w * 0.23;
        }
        if d.top_songs.is_empty() {
            self.g.fit(Face::Text, 15.0, x + 8.0, r.y + 190.0, w - 16.0, white(0.65), tr(l, "Your recap grows as you listen in Lowglow."));
            return;
        }
        let half = (w - 14.0) / 2.0;
        self.card(x, r.y + 164.0, half, 326.0, "Top artists");
        self.card(x + half + 14.0, r.y + 164.0, half, 326.0, "Top songs");
        for i in 0..5 {
            let ry = r.y + 236.0 + i as f32 * 52.0;
            let size = 20.0;
            if let Some((name, min)) = d.top_artists.get(i) {
                self.g.text(Face::Bold, size, x + 24.0, ry + 6.0, c, &(i + 1).to_string());
                self.g.fit(Face::Bold, 15.0, x + 54.0, ry - 2.0, half - 80.0, white(0.96), name);
                self.g.text(Face::Text, 12.5, x + 54.0, ry + 16.0, white(0.6), &format!("{min} {}", tr(l, "min")));
            }
            if let Some((name, artist, plays)) = d.top_songs.get(i) {
                let sx = x + half + 14.0;
                self.g.text(Face::Bold, size, sx + 24.0, ry + 6.0, c, &(i + 1).to_string());
                self.g.fit(Face::Bold, 15.0, sx + 54.0, ry - 2.0, half - 130.0, white(0.96), name);
                self.g.fit(Face::Text, 12.5, sx + 54.0, ry + 16.0, half - 130.0, white(0.6), artist);
                let n = format!("{plays}×");
                let tw = self.g.width(Face::Bold, 15.0, &n);
                self.g.text(Face::Bold, 15.0, sx + half - 24.0 - tw, ry + 6.0, white(0.8), &n);
            }
        }
    }

    fn search(&mut self, q: &str, w: f32, h: f32) {
        self.modal = false;
        self.g.fill(rect(0.0, 0.0, w, h), 0.0, [0.02, 0.015, 0.04, 0.55]);
        let pw = (w - 80.0).min(620.0);
        let r = rect((w - pw) / 2.0, h * 0.26, pw, 122.0);
        self.glass(r, 24.0, 0.88);
        let f = rect(r.x + 12.0, r.y + 12.0, pw - 24.0, 48.0);
        self.g.glass(f, 24.0, white(0.10), 0.2);
        self.g.icon(SEARCH, 19.0, f.x + 26.0, f.y + 24.0, white(0.8));
        let x = f.x + 48.0;
        if q.is_empty() {
            self.g.text(Face::Text, 17.0, x + 4.0, f.y + 30.0, white(0.45), tr(self.lang, "Search for a song or artist, or paste a link"));
        }
        // Keep the end of long queries in view.
        let mut from = 0;
        while self.g.width(Face::Text, 17.0, &q[from..]) > f.w - 100.0 {
            from += q[from..].chars().next().map_or(1, |c| c.len_utf8());
        }
        let end = self.g.text(Face::Text, 17.0, x, f.y + 30.0, white(1.0), &q[from..]);
        let c = self.accent(1.0);
        self.g.fill(rect(end + 1.0, f.y + 14.0, 2.0, 20.0), 1.0, c);
        let mut x = r.x + 18.0;
        for (k, t) in [("Enter", "Search"), ("Esc", "Close")] {
            let kw = self.g.width(Face::Bold, 12.0, k);
            self.g.fill(rect(x, r.y + 78.0, kw + 16.0, 24.0), 7.0, white(0.13));
            self.g.text(Face::Bold, 12.0, x + 8.0, r.y + 94.0, white(0.95), k);
            x = self.g.text(Face::Text, 12.5, x + kw + 25.0, r.y + 94.0, white(0.6), tr(self.lang, t)) + 20.0;
        }
        let shut = self.icon_button(CLOSE, 17.0, f.x + f.w - 24.0, f.y + 24.0, false);
        if self.click && (shut || !r.has(self.mouse)) {
            self.query = None;
        }
    }
}

fn clipboard() -> String {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default()
}

/// 2048-point FFT folded into logarithmic bands, 0..1.
fn spectrum(x: &[f32; TAP]) -> [f32; BANDS] {
    const N: usize = TAP;
    let mut re = [0f32; N];
    let mut im = [0f32; N];
    for i in 0..N {
        // Leans towards the newest samples, so a beat shows as soon as it is heard.
        let at = (i as f32 / N as f32).powf(2.2);
        let w = 0.5 - 0.5 * (std::f32::consts::TAU * at).cos();
        re[i.reverse_bits() >> (usize::BITS - N.trailing_zeros())] = x[i] * w;
    }
    let mut len = 2;
    while len <= N {
        let a = -std::f32::consts::TAU / len as f32;
        for k in 0..len / 2 {
            let (s, c) = (a * k as f32).sin_cos();
            let mut i = k;
            while i < N {
                let j = i + len / 2;
                let (r, m) = (re[j] * c - im[j] * s, re[j] * s + im[j] * c);
                (re[j], im[j]) = (re[i] - r, im[i] - m);
                re[i] += r;
                im[i] += m;
                i += len;
            }
        }
        len *= 2;
    }
    let edge = |b: usize| (2.0 * (420.0f32).powf(b as f32 / BANDS as f32)) as usize;
    std::array::from_fn(|b| {
        let (lo, hi) = (edge(b), edge(b + 1).max(edge(b) + 1));
        let p = (lo..hi).map(|i| re[i].hypot(im[i])).fold(0.0, f32::max) / (N as f32 / 4.0);
        let db = 20.0 * (p + 1e-6).log10() + b as f32 * 0.55;
        ((db + 52.0) / 46.0).clamp(0.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_lands_in_its_band() {
        let peak = |hz: f32| {
            let x = std::array::from_fn(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / 44_100.0).sin());
            let s = spectrum(&x);
            (0..BANDS).max_by(|&a, &b| s[a].total_cmp(&s[b])).unwrap()
        };
        assert!(peak(80.0) < 6 && peak(1000.0) > peak(80.0) + 6 && peak(8000.0) > peak(1000.0) + 6);
        assert!(spectrum(&[0.0; TAP]).iter().all(|v| *v < 0.01));
    }
}
