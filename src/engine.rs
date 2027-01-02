//! Everything that talks to Spotify, on one background thread. The UI reads `Shared` and sends `Cmd`.
use crate::dsp::EQ;
use crate::store::{Listen, Settings, Year};
use crate::{demo, discord, local};
use crate::mixer::{Frame, Mixer, RATE};
use librespot_core::{
    Session, SessionConfig, SpotifyId, SpotifyUri, authentication::Credentials, cache::Cache,
};
use librespot_metadata::{Lyrics, Metadata, Playlist, Track};
use librespot_playback::{
    audio_backend::{Sink, SinkResult},
    config::{Bitrate, PlayerConfig},
    convert::Converter,
    decoder::AudioPacket,
    mixer::NoOpVolume,
    player::{Player, PlayerEvent},
};
use librespot_protocol::playlist4_external::SelectedListContent;
use protobuf::Message;
use std::collections::{HashMap, HashSet};
use crate::artists::{self, Artist};
use crate::likes;
use crate::people::{self, Person, Profile};
use crate::soloist::{self, Ev, Solo};
use crate::{covers, logfile};
use serde_json::json;
use crate::update::{self, Update};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const MAX_TRACKS: usize = 5000;

pub enum Cmd {
    /// Starts sign-in, or cancels one that is waiting for the browser.
    Login,
    SignedIn(Result<String, String>),
    Open { uri: String, title: String },
    Search(String),
    /// Look someone up by account name.
    Profile(String),
    Artist { uri: String, name: String },
    /// Save a song to Liked Songs, or take it out.
    Like(String, bool),
    /// Put a song right after the current one.
    PlayNext(String),
    /// Put a song behind the others that were added.
    Enqueue(String),
    /// Play a song at once, then go on with what was coming up.
    PlayNow(String),
    /// Go to the n-th song coming up, if it is still this one.
    Jump(usize, String),
    /// Play a list from its start, or from anywhere in it while shuffling.
    PlayAll(Arc<Vec<String>>),
    /// Metadata wanted for rows that are on screen.
    Need(Vec<String>),
    Play(usize),
    Toggle,
    Next,
    Prev,
    Seek(u32),
    Volume(f32),
    Shuffle,
    Repeat,
    Crossfade,
    Visual(usize),
    /// Show the cover large below the playlists, or not.
    Big(bool),
    /// Open the local library, adding these dropped files or folders first.
    Local(Vec<PathBuf>),
    Ended(u64),
    Failed(u64),
    Eq([f32; EQ]),
    Fx(f32, f32),
    Sleep(Sleep),
    Lang(usize),
    Discord(bool, String),
    Year,
    /// Play these songs without opening them as a list.
    PlayThese(Arc<Vec<String>>, usize),
    /// Open a mix built around a song.
    Radio { uri: String, name: String },
    /// Small pictures wanted for what is on screen.
    Thumbs(Vec<String>),
    /// Try the song at this place in the queue again, if it is still the current one.
    Retry(usize, String),
    Solo(Ev),
    SoloOn(bool),
    SoloGet,
    SoloKey(String),
    SoloDone(Result<(), (Solo, String)>),
    Browse(String),
    Copy(String),
    /// Follow a person (by account name) or an artist (by address), or stop.
    Follow(String, bool),
    /// Show the folder that holds the log.
    Folder,
    /// Fetch the newer version that was found, then restart into it.
    Update,
    /// Move the program to its fixed place, with shortcuts.
    Settle,
    /// The window is gone: let go of everything, then answer.
    Quit(std::sync::mpsc::Sender<()>),
}

/// What the home screen offers.
#[derive(Default, Clone)]
pub struct Home {
    pub recent: Vec<String>,
    /// Songs from the user's own likes, changing daily.
    pub picks: Arc<Vec<String>>,
    pub mixes: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sleep {
    Off,
    Until(std::time::Instant),
    EndOfSong,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    SignedOut,
    SigningIn,
    Connecting,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub name: String,
    pub artist: String,
    /// Name and address of each artist; empty for local files.
    pub artists: Vec<(String, String)>,
    pub album: String,
    pub ms: u32,
    pub cover: String,
    /// Name of its small picture.
    pub thumb: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: u32,
    pub end: u32,
    /// (start ms, byte offset, byte end) into `text`.
    pub words: Vec<(u32, usize, usize)>,
    pub text: String,
}

pub struct Cover {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

pub struct State {
    pub status: Status,
    pub notice: String,
    pub user: String,
    pub playlists: Vec<(String, String)>,
    /// Playlist address to picture name.
    pub art: HashMap<String, String>,
    pub home: Home,
    /// Loaded pictures on their way to the graphics card; None if there is none.
    pub thumbs: Vec<(String, Option<Vec<u8>>)>,
    pub solo: Solo,
    pub update: Update,
    /// Close, then start this program.
    pub restart: Option<PathBuf>,
    /// Spotify will not let the built-in player play on this account.
    pub refused: bool,
    /// Address of the open list.
    pub uri: String,
    pub title: String,
    pub list: Arc<Vec<String>>,
    pub loading: bool,
    /// Who made the open list; the name fills in once known.
    pub owner: Option<Person>,
    /// The user themselves.
    pub me: Option<Person>,
    pub profile: Option<Arc<Profile>>,
    pub artist: Option<Arc<Artist>>,
    /// Liked songs, by `likes::key`; None until they are known.
    pub likes: Option<HashSet<u64>>,
    /// The songs coming up.
    pub next: Arc<Vec<String>>,
    pub meta: HashMap<String, Arc<Meta>>,
    pub now: Option<(String, Arc<Meta>)>,
    pub playing: bool,
    pub set: Settings,
    pub sleep: Sleep,
    pub year: Option<Year>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub lyrics: Arc<Vec<Line>>,
    /// Taken by the UI once uploaded, so the pixels never stay in RAM.
    pub cover: Option<Cover>,
    pub palette: [[f32; 3]; 3],
}

pub struct Shared {
    pub state: Mutex<State>,
    pub mixer: Mixer,
    listen: Mutex<Listen>,
    demo: bool,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
        (self.wake)();
    }
    /// Save what only lives in memory; called when the window closes.
    pub fn close(&self) {
        if !self.demo {
            self.listen.lock().unwrap().flush();
            self.state.lock().unwrap().set.save();
        }
    }
    fn notice(&self, s: impl Into<String>) {
        let s = s.into();
        self.set(|st| st.notice = s);
    }
}

fn shared(set: &Settings, demo: bool, wake: Box<dyn Fn() + Send + Sync>) -> Arc<Shared> {
    Arc::new(Shared {
        state: Mutex::new(State {
            status: Status::SignedOut,
            notice: String::new(),
            user: String::new(),
            playlists: vec![],
            art: HashMap::new(),
            home: Home::default(),
            thumbs: vec![],
            solo: Solo::Off,
            update: Update::None,
            restart: None,
            refused: false,
            uri: String::new(),
            title: String::new(),
            list: Arc::default(),
            loading: false,
            owner: None,
            me: None,
            profile: None,
            artist: None,
            likes: None,
            next: Arc::default(),
            meta: HashMap::new(),
            now: None,
            playing: false,
            set: set.clone(),
            sleep: Sleep::Off,
            year: None,
            shuffle: false,
            repeat: Repeat::Off,
            lyrics: Arc::default(),
            cover: None,
            palette: demo::PALETTE,
        }),
        mixer: Mixer::new(),
        listen: Mutex::default(),
        demo,
        wake,
    })
}

pub fn start(demo: bool, wake: Box<dyn Fn() + Send + Sync>) -> (Arc<Shared>, mpsc::UnboundedSender<Cmd>) {
    let set = if demo { Settings::default() } else { Settings::load() };
    let shared = shared(&set, demo, wake);
    shared.mixer.set_volume(set.volume);
    shared.mixer.set_eq(set.eq);
    shared.mixer.set_fx(set.width, set.room);
    let (tx, rx) = mpsc::unbounded_channel();
    let s = shared.clone();
    let back = tx.clone();
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(4)
                .thread_stack_size(1 << 20)
                .enable_all()
                .build()
                .expect("runtime");
            let sound = Sound::open(&s);
            if !demo {
                rt.spawn(look_for_updates(s.clone()));
            }
            rt.block_on(async {
                let mut e = Engine::new(s, demo, back);
                e.sound = Some(sound);
                e.run(rx).await;
            });
        })
        .expect("engine thread");
    (shared, tx)
}

#[cfg(all(test, windows))]
pub fn silent_shared() -> Arc<Shared> {
    shared(&Settings::default(), true, Box::new(|| {}))
}

async fn look_for_updates(s: Arc<Shared>) {
    loop {
        if let Some(r) = update::check().await {
            log::info!("version {} is out", r.version);
            s.set(|s| {
                if !matches!(s.update, Update::Getting(_)) {
                    s.update = Update::Ready(r);
                }
            });
        }
        tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
    }
}

// ---- audio output -------------------------------------------------------------------------

struct Out {
    shared: Arc<Shared>,
    buf: [Frame; 256],
    at: usize,
}

impl Iterator for Out {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.at == 512 {
            self.shared.mixer.read(&mut self.buf);
            self.at = 0;
        }
        let v = self.buf[self.at / 2][self.at % 2];
        self.at += 1;
        Some(v)
    }
}

impl rodio::Source for Out {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        RATE as u32
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// The sound card, reopened when it goes away.
struct Sound {
    shared: Arc<Shared>,
    stream: Option<rodio::OutputStream>,
    lost: Arc<AtomicBool>,
    /// Stops the stand-in that keeps time without a sound card.
    stand_in: Option<Arc<AtomicBool>>,
    calls: u64,
    alive: std::time::Instant,
    tried: std::time::Instant,
}

impl Sound {
    fn open(shared: &Arc<Shared>) -> Self {
        let now = std::time::Instant::now();
        let mut s = Sound { shared: shared.clone(), stream: None, lost: Arc::default(), stand_in: None, calls: 0, alive: now, tried: now };
        if let Err(e) = s.connect() {
            log::error!("no sound device: {e}");
            shared.notice(format!("No audio device: {e}"));
            s.keep_time();
        }
        s
    }

    fn out(&self) -> Out {
        Out { shared: self.shared.clone(), buf: [[0.0; 2]; 256], at: 512 }
    }

    fn connect(&mut self) -> Result<(), rodio::StreamError> {
        self.tried = std::time::Instant::now();
        self.stream = None;
        self.lost = Arc::default();
        let (lost, mut said) = (self.lost.clone(), 0);
        let told = move |e: rodio::cpal::StreamError| {
            if said < 5 {
                log::warn!("sound device: {e}");
                said += 1;
            }
            if matches!(e, rodio::cpal::StreamError::DeviceNotAvailable) {
                lost.store(true, Relaxed);
            }
        };
        let mut s = match rodio::OutputStreamBuilder::from_default_device().and_then(|b| b.with_error_callback(told).open_stream()) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("default sound device: {e}");
                rodio::OutputStreamBuilder::open_default_stream()?
            }
        };
        s.log_on_drop(false);
        log::info!("sound device open: {:?}", s.config());
        if let Some(t) = self.stand_in.take() {
            t.store(true, Relaxed);
        }
        s.mixer().add(self.out());
        self.stream = Some(s);
        (self.calls, self.alive) = (self.shared.mixer.calls(), std::time::Instant::now());
        Ok(())
    }

    /// Keep time moving without a sound card, so the rest of the app still works.
    fn keep_time(&mut self) {
        let (mut out, stop) = (self.out(), Arc::new(AtomicBool::new(false)));
        self.stand_in = Some(stop.clone());
        std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            let mut n = 0u64;
            while !stop.load(Relaxed) {
                while n < t0.elapsed().as_millis() as u64 * RATE as u64 / 1000 {
                    out.shared.mixer.read(&mut out.buf);
                    n += 256;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    }

    /// A working device asks for sound many times a second, even in silence.
    fn check(&mut self) {
        let calls = self.shared.mixer.calls();
        if calls != self.calls {
            (self.calls, self.alive) = (calls, std::time::Instant::now());
        }
        let since = self.tried.elapsed().as_secs();
        if self.stand_in.is_some() {
            if since >= 10 {
                let _ = self.connect();
            }
            return;
        }
        let dead = self.lost.load(Relaxed) || self.alive.elapsed().as_millis() > 2000;
        if dead && since >= 2 {
            log::warn!("the sound device stopped; opening it again");
            if let Err(e) = self.connect() {
                log::error!("no sound device: {e}");
                self.shared.notice(format!("No audio device: {e}"));
                self.keep_time();
            }
        }
    }
}

struct RingSink(Arc<Shared>);
impl Sink for RingSink {
    fn write(&mut self, p: AudioPacket, _: &mut Converter) -> SinkResult<()> {
        if let Ok(s) = p.samples() {
            self.0.mixer.write(0, s.chunks_exact(2).map(|c| [c[0] as f32, c[1] as f32]));
        }
        Ok(())
    }
}

// ---- engine -------------------------------------------------------------------------------

struct Engine {
    tx: mpsc::UnboundedSender<Cmd>,
    retry_at: std::time::Instant,
    /// Number of the latest demo or local decoder; Spotify is source 0.
    source: u64,
    saved: Settings,
    save_at: std::time::Instant,
    ticked: std::time::Instant,
    discord: Option<(String, std::sync::mpsc::Sender<Option<discord::Song>>)>,
    told: Option<(String, bool, bool)>,
    s: Arc<Shared>,
    demo: bool,
    cache: Option<Cache>,
    /// People looked up so far, by account name.
    people: Arc<Mutex<HashMap<String, Person>>>,
    sound: Option<Sound>,
    /// Since when there has been nothing to hear although a song is playing.
    dry: Option<std::time::Instant>,
    /// How often the current stretch of music has been asked for again.
    stalls: u32,
    /// Everything there is has been decoded.
    done: bool,
    /// Some of the current song has been heard.
    sounding: bool,
    session: Option<Session>,
    player: Option<Arc<Player>>,
    events: Option<mpsc::UnboundedReceiver<PlayerEvent>>,
    fetches: Arc<Semaphore>,
    queue: Arc<Vec<String>>,
    order: Vec<usize>,
    /// Counts changes to the play order.
    changes: u64,
    /// Place in `order` of the last song that was added by hand; stale once it is passed.
    added: usize,
    /// What `State::next` was last made from.
    shown: (Option<usize>, u64, bool),
    /// Position in `order` the decoder is on; playback may still be on the one before.
    dec: usize,
    heard: Option<usize>,
    failures: usize,
    open_seq: Arc<std::sync::atomic::AtomicU64>,
    /// Any song has played through the built-in player since the start.
    played: bool,
    loaded: std::time::Instant,
    solo: Option<soloist::Handle>,
    solo_active: bool,
    /// Soloist is the device this account plays on. Otherwise commands would steer the phone.
    solo_here: bool,
    /// The song asked for was asked for twice.
    again: bool,
    /// Asked Soloist for a song it has not confirmed yet.
    pending: bool,
    /// Place in the queue already handed to Soloist to follow on.
    queued: Option<usize>,
    told_volume: f32,
    /// Start the current song as soon as Soloist is ready.
    resume: bool,
}

impl Engine {
    fn new(s: Arc<Shared>, demo: bool, tx: mpsc::UnboundedSender<Cmd>) -> Self {
        let saved = s.state.lock().unwrap().set.clone();
        Engine {
            tx,
            retry_at: std::time::Instant::now(),
            source: 0,
            saved,
            save_at: std::time::Instant::now(),
            ticked: std::time::Instant::now(),
            discord: None,
            told: None,
            s,
            demo,
            cache: Cache::new(Some(crate::store::dir()), None, None, None).ok(),
            sound: None,
            people: Arc::default(),
            dry: None,
            stalls: 0,
            done: false,
            sounding: false,
            session: None,
            player: None,
            events: None,
            fetches: Arc::new(Semaphore::new(6)),
            queue: Arc::default(),
            order: vec![],
            changes: 0,
            added: 0,
            shown: (None, 0, false),
            dec: 0,
            heard: None,
            failures: 0,
            open_seq: Arc::default(),
            played: false,
            loaded: std::time::Instant::now(),
            solo: None,
            solo_active: false,
            solo_here: false,
            again: false,
            pending: false,
            queued: None,
            told_volume: -1.0,
            resume: false,
        }
    }

    async fn run(&mut self, mut rx: mpsc::UnboundedReceiver<Cmd>) {
        if self.demo {
            self.s.set(demo::fill);
        } else if let Some(c) = self.cache.as_ref().and_then(|c| c.credentials()) {
            self.connect(c).await;
        }
        if !self.demo {
            tokio::task::spawn_blocking(covers::tidy);
        }
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let ev = async {
                match self.events.as_mut() {
                    Some(e) => e.recv().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                c = rx.recv() => match c { Some(c) => self.cmd(c).await, None => return },
                e = ev => match e { Some(e) => self.event(e), None => self.events = None },
                _ = tick.tick() => self.tick().await,
            }
        }
    }

    fn sign_in(&mut self) {
        if self.s.state.lock().unwrap().status == Status::SigningIn {
            // The library waits for one browser callback; an empty one makes it give up.
            std::thread::spawn(|| {
                use std::io::Write;
                if let Ok(mut c) = std::net::TcpStream::connect("127.0.0.1:8898") {
                    let _ = c.write_all(b"GET / HTTP/1.1\r\n\r\n");
                }
            });
            return;
        }
        self.s.set(|s| {
            s.status = Status::SigningIn;
            s.notice = "Finish signing in in your browser".into();
        });
        let (tx, rt) = (self.tx.clone(), tokio::runtime::Handle::current());
        // Its own thread, because waiting for the browser blocks.
        std::thread::spawn(move || {
            let id = SessionConfig::default().client_id;
            let r = librespot_oauth::OAuthClientBuilder::new(&id, "http://127.0.0.1:8898/login", vec!["streaming"])
                .open_in_browser()
                .with_custom_message("<h2>Signed in. You can close this tab.</h2>")
                .build()
                .and_then(|c| rt.block_on(c.get_access_token_async()));
            let r = r.map(|t| t.access_token).map_err(|e| match e {
                librespot_oauth::OAuthError::AuthCodeNotFound { .. } => "Sign-in was cancelled".into(),
                e => format!("Sign-in failed: {e}"),
            });
            let _ = tx.send(Cmd::SignedIn(r));
        });
    }

    async fn connect(&mut self, creds: Credentials) {
        self.s.set(|s| {
            s.status = Status::Connecting;
            s.notice.clear();
        });
        let session = Session::new(SessionConfig::default(), self.cache.clone());
        if let Err(e) = session.connect(creds, true).await {
            self.s.set(|s| {
                s.status = Status::SignedOut;
                s.notice = format!("Could not connect to Spotify: {e}");
            });
            return;
        }
        match &self.player {
            Some(p) => p.set_session(session.clone()),
            None => {
                let cfg = PlayerConfig { bitrate: Bitrate::Bitrate320, gapless: true, ..Default::default() };
                let sink = self.s.clone();
                let p = Player::new(cfg, session.clone(), Box::new(NoOpVolume), move || Box::new(RingSink(sink)));
                self.events = Some(p.get_player_event_channel());
                self.player = Some(p);
            }
        }
        self.session = Some(session.clone());
        let user = session.username();
        self.s.set(|s| {
            s.status = Status::Ready;
            s.user = user.clone();
        });
        let s = self.s.clone();
        tokio::spawn(async move {
            match playlists(&session).await {
                Ok(p) => s.set(|st| {
                    st.art = p.iter().map(|p| (p.0.clone(), p.2.clone())).collect();
                    st.playlists = p.into_iter().map(|p| (p.0, p.1)).collect();
                }),
                Err(e) => s.notice(format!("Could not load playlists: {e}")),
            }
        });
        let (s, ses, name) = (self.s.clone(), self.session.clone(), user.clone());
        tokio::spawn(async move {
            // Without an answer the account name will do.
            let me = match &ses {
                Some(ses) => people::meet(ses, &name).await.ok(),
                None => None,
            };
            s.set(|s| s.me = Some(me.unwrap_or(Person { name: name.clone(), user: name, art: String::new() })));
        });
        self.home(user);
        if self.saved.solo && self.solo.is_none() {
            self.start_solo();
        }
    }

    fn open(&mut self, uri: String, title: String) {
        use std::sync::atomic::Ordering::SeqCst;
        let Some(session) = self.session.clone() else {
            if !self.demo && self.s.state.lock().unwrap().status == Status::SignedOut {
                self.sign_in();
            }
            if self.demo {
                self.s.set(|s| demo::open(s, uri, title));
            }
            return;
        };
        let seq = self.open_seq.fetch_add(1, SeqCst) + 1;
        let cur = self.open_seq.clone();
        self.s.set(|s| {
            s.title = title;
            s.uri = uri.clone();
            s.list = Arc::default();
            s.loading = true;
            s.owner = None;
        });
        let s = self.s.clone();
        let people = self.people.clone();
        tokio::spawn(async move {
            let mut owner = String::new();
            let r = tracks(&session, &uri, &mut owner).await;
            if cur.load(SeqCst) != seq {
                return; // something else was opened meanwhile
            }
            s.set(|st| {
                st.loading = false;
                match r {
                    Ok(l) => st.list = Arc::new(l),
                    Err(e) => st.notice = format!("Could not open this list: {e}"),
                }
            });
            if owner.is_empty() {
                return;
            }
            let known = people.lock().unwrap().get(&owner).cloned();
            let who = match known {
                Some(p) => p,
                None => match people::meet(&session, &owner).await {
                    Ok(p) => {
                        people.lock().unwrap().insert(owner, p.clone());
                        p
                    }
                    Err(e) => {
                        log::info!("no profile for a list's owner: {e}");
                        Person { name: owner.clone(), user: owner, art: String::new() }
                    }
                },
            };
            if cur.load(SeqCst) == seq {
                s.set(|s| s.owner = Some(who));
            }
        });
    }

    fn profile(&mut self, user: String) {
        let blank = Profile { who: Person { name: String::new(), user: user.clone(), art: String::new() }, loading: true, ..Default::default() };
        if self.demo {
            return self.s.set(|s| s.profile = Some(Arc::new(demo::profile(&user))));
        }
        let Some(session) = self.session.clone() else { return };
        self.s.set(|s| s.profile = Some(Arc::new(blank.clone())));
        let s = self.s.clone();
        tokio::spawn(async move {
            let p = people::visit(&session, &user).await.unwrap_or_else(|e| {
                log::warn!("could not load a profile: {e}");
                Profile { loading: false, failed: true, ..blank }
            });
            s.set(|s| {
                // Someone else may have been opened meanwhile.
                if s.profile.as_ref().is_some_and(|o| o.who.user == user) {
                    s.art.extend(p.lists.iter().map(|l| (l.0.clone(), l.2.clone())));
                    s.profile = Some(Arc::new(p));
                }
            });
        });
    }

    fn follow(&mut self, user: String, on: bool) {
        // The page may show someone else by the time an answer comes.
        fn mark(s: &mut State, user: &str, on: bool) {
            if let Some(p) = s.profile.as_mut().filter(|p| p.who.user == user && p.mine != on) {
                let p = Arc::make_mut(p);
                p.mine = on;
                p.followers = p.followers.map(|n| if on { n + 1 } else { n.saturating_sub(1) });
            }
            if let Some(a) = s.artist.as_mut().filter(|a| a.who.user == user && a.mine != on) {
                Arc::make_mut(a).mine = on;
            }
        }
        self.s.set(|s| mark(s, &user, on));
        let Some(session) = self.session.clone().filter(|_| !self.demo) else { return };
        let s = self.s.clone();
        tokio::spawn(async move {
            let r = if user.starts_with("spotify:artist:") {
                artists::follow(&session, &user, on).await
            } else {
                people::follow(&session, &user, on).await
            };
            if let Err(e) = r {
                log::warn!("could not {} someone: {e}", if on { "follow" } else { "unfollow" });
                s.set(|s| {
                    mark(s, &user, !on);
                    s.notice = crate::i18n::tr(s.set.lang, "Spotify did not accept this. Nothing was changed.").into();
                });
            }
        });
    }

    fn artist(&mut self, uri: String, name: String) {
        if self.demo {
            return self.s.set(|s| s.artist = Some(Arc::new(demo::artist(&uri))));
        }
        let Some(session) = self.session.clone() else { return };
        let blank = Artist { who: Person { user: uri.clone(), name, art: String::new() }, loading: true, ..Default::default() };
        self.s.set(|s| s.artist = Some(Arc::new(blank.clone())));
        let s = self.s.clone();
        tokio::spawn(async move {
            let a = artists::visit(&session, &uri, &session.username()).await.unwrap_or_else(|e| {
                log::warn!("could not load an artist: {e}");
                Artist { loading: false, failed: true, ..blank }
            });
            s.set(|s| {
                if s.artist.as_ref().is_some_and(|o| o.who.user == uri) {
                    s.art.extend(a.albums.iter().chain(&a.singles).map(|r| (r.uri.clone(), r.art.clone())));
                    s.artist = Some(Arc::new(a));
                }
            });
        });
    }

    async fn cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Login => self.sign_in(),
            Cmd::SignedIn(Ok(token)) => self.connect(Credentials::with_access_token(token)).await,
            Cmd::SignedIn(Err(e)) => self.s.set(|s| {
                s.status = Status::SignedOut;
                s.notice = e;
            }),
            Cmd::Open { uri, title } => self.open(uri, title),
            Cmd::Profile(user) => self.profile(user),
            Cmd::Artist { uri, name } => self.artist(uri, name),
            Cmd::Like(uri, on) => self.like(uri, on),
            Cmd::PlayNext(uri) => self.play_next(uri),
            Cmd::Enqueue(uri) => self.enqueue(uri),
            Cmd::PlayNow(uri) if self.heard.is_some() && !self.order.is_empty() => {
                self.insert(self.dec, uri);
                self.load(self.dec + 1, 0);
            }
            Cmd::PlayNow(uri) => self.play_next(uri),
            Cmd::Jump(n, uri) => {
                if let Some(h) = self.heard && !self.order.is_empty() {
                    let pos = (h + 1 + n) % self.order.len();
                    if self.uri(pos) == Some(&uri) {
                        self.load(pos, 0);
                    }
                }
            }
            Cmd::PlayAll(l) => {
                let from = if self.s.state.lock().unwrap().shuffle { dice() as usize % l.len().max(1) } else { 0 };
                self.queue = l;
                self.play_at(from);
            }
            Cmd::Search(q) => {
                let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
                if self.demo || q.is_empty() {
                    return;
                }
                if let Some(uri) = link(&q) {
                    return self.open(uri, q);
                }
                self.open(format!("spotify:search:{}", encode(&q)), format!("Results for {q}"));
            }
            Cmd::Need(uris) => uris.into_iter().for_each(|u| self.need(u)),
            Cmd::Play(i) => {
                self.queue = self.s.state.lock().unwrap().list.clone();
                self.play_at(i);
            }
            Cmd::PlayThese(l, i) => {
                self.queue = l;
                self.play_at(i);
            }
            Cmd::Radio { uri, name } => {
                let (Some(session), Ok(u)) = (self.session.clone(), SpotifyUri::from_uri(&uri)) else { return };
                self.s.set(|s| {
                    (s.title, s.uri, s.list, s.loading) = (name.clone(), "radio".into(), Arc::default(), true);
                });
                let (tx, s) = (self.tx.clone(), self.s.clone());
                tokio::spawn(async move {
                    let r = session.spclient().get_radio_for_track(&u).await;
                    let v: serde_json::Value = r.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
                    match v["mediaItems"][0]["uri"].as_str() {
                        Some(p) => drop(tx.send(Cmd::Open { uri: p.into(), title: name })),
                        None => s.set(|s| {
                            s.loading = false;
                            s.notice = "Spotify has no mix for this song".into();
                        }),
                    }
                });
            }
            Cmd::Thumbs(ids) => ids.into_iter().for_each(|i| self.thumb(i)),
            Cmd::Retry(pos, uri) => {
                if self.dec == pos && self.uri(pos) == Some(&uri) && !self.solo_active && self.s.state.lock().unwrap().playing {
                    self.load(pos, 0);
                }
            }
            Cmd::Solo(e) => self.solo_event(e),
            Cmd::SoloOn(on) => {
                self.s.set(|s| {
                    s.set.solo = on;
                    s.refused = false;
                });
                if on {
                    self.start_solo();
                } else {
                    if self.solo_active {
                        self.stop_here();
                    }
                    (self.solo, self.solo_active) = (None, false);
                    self.s.set(|s| s.solo = Solo::Off);
                }
            }
            Cmd::SoloGet => {
                let tx = self.tx.clone();
                self.solo = None;
                tokio::spawn(async move {
                    let r = soloist::download(&tx).await;
                    let _ = tx.send(Cmd::SoloDone(r.map_err(|e| (Solo::Missing, e))));
                });
            }
            Cmd::SoloKey(k) => {
                let tx = self.tx.clone();
                self.solo = None;
                self.s.set(|s| s.solo = Solo::Starting);
                tokio::spawn(async move {
                    // The old one must have let go of its folder.
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    let r = soloist::save_key(&k).await;
                    let _ = tx.send(Cmd::SoloDone(r.map_err(|e| (Solo::NeedKey, e))));
                });
            }
            Cmd::SoloDone(Ok(())) => self.start_solo(),
            Cmd::SoloDone(Err((back, why))) => {
                log::warn!("soloist setup: {why}");
                self.s.set(|s| (s.solo, s.notice) = (back, why));
            }
            Cmd::Browse(url) => browse(&url),
            Cmd::Copy(t) => match arboard::Clipboard::new().and_then(|mut c| c.set_text(t)) {
                Ok(()) => self.s.set(|s| s.notice = crate::i18n::tr(s.set.lang, "Link copied").into()),
                Err(e) => self.s.notice(e.to_string()),
            },
            Cmd::Follow(user, on) => self.follow(user, on),
            Cmd::Folder => browse(&crate::store::dir().to_string_lossy()),
            Cmd::Update => {
                let found = std::mem::take(&mut self.s.state.lock().unwrap().update);
                let Update::Ready(r) = found else { return self.s.set(|s| s.update = found) };
                self.s.set(|s| s.update = Update::Getting(0));
                let s = self.s.clone();
                tokio::spawn(async move {
                    match update::fetch(&r, |p| s.set(|s| s.update = Update::Getting(p))).await {
                        Ok(exe) => {
                            log::info!("updated to {}", r.version);
                            s.set(|s| s.restart = Some(exe));
                        }
                        Err(e) => {
                            log::warn!("{e}");
                            s.set(|s| (s.update, s.notice) = (Update::Ready(r), e));
                        }
                    }
                });
            }
            Cmd::Settle => {
                let s = self.s.clone();
                std::thread::spawn(move || match update::settle() {
                    Ok(exe) => s.set(|s| s.restart = Some(exe)),
                    Err(e) => {
                        log::warn!("shortcuts: {e}");
                        s.notice(e);
                    }
                });
            }
            Cmd::Quit(done) => {
                if self.solo_active {
                    self.stop_here();
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
                if self.solo.take().is_some() {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                let _ = done.send(());
            }
            Cmd::Toggle if self.solo_active => {
                let on = !self.s.state.lock().unwrap().playing;
                let (item, ms) = self.s.mixer.position().unwrap_or((self.dec, 0));
                if on && !self.solo_here {
                    // Another device took over, or nothing was started yet: bring this song here.
                    return self.load(item, ms);
                }
                self.tell(if on { "play" } else { "pause" }, json!({}));
                self.s.mixer.external(item, ms, on);
                self.s.set(|s| s.playing = on);
            }
            Cmd::Seek(ms) if self.solo_active => {
                let playing = self.s.state.lock().unwrap().playing;
                self.tell("seek", json!({ "position_ms": ms }));
                self.s.mixer.external(self.dec, ms, playing);
                self.s.set(|_| ());
            }
            Cmd::Toggle => {
                if self.heard.is_none() {
                    return;
                }
                if self.s.mixer.drained() && !self.s.state.lock().unwrap().playing {
                    return self.load(self.dec, 0);
                }
                self.s.set(|s| s.playing = !s.playing);
                self.s.mixer.pause(!self.s.state.lock().unwrap().playing);
            }
            Cmd::Next => {
                if let Some(h) = self.heard && !self.order.is_empty() {
                    self.load((h + 1) % self.order.len(), 0);
                }
            }
            Cmd::Prev => {
                if let Some(h) = self.heard {
                    let ms = self.s.mixer.position().map_or(0, |p| p.1);
                    self.load(if ms > 3000 { h } else { h.saturating_sub(1) }, 0);
                }
            }
            Cmd::Seek(ms) => {
                if let Some(h) = self.heard {
                    self.load(h, ms);
                }
            }
            Cmd::Volume(v) => {
                self.s.mixer.set_volume(v);
                self.s.set(|s| s.set.volume = v.clamp(0.0, 1.0));
            }
            Cmd::Shuffle => {
                self.s.set(|s| s.shuffle = !s.shuffle);
                let on = self.s.state.lock().unwrap().shuffle;
                // The decoder may already be on the next track; keep both and reorder the rest.
                if let Some(h) = self.heard && !self.order.is_empty() {
                    let ms = self.s.mixer.position().map_or(0, |p| p.1);
                    let cur = self.order[h];
                    let ahead = self.dec != h;
                    self.reorder(cur, on);
                    self.heard = Some(self.dec);
                    if ahead {
                        self.load(self.dec, ms);
                    } else {
                        self.s.mixer.relabel(self.dec);
                    }
                }
            }
            Cmd::Repeat => self.s.set(|s| {
                s.repeat = match s.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                }
            }),
            Cmd::Crossfade => self.s.set(|s| s.set.crossfade = !s.set.crossfade),
            Cmd::Visual(n) => self.s.set(|s| s.set.visual = n),
            Cmd::Big(on) => self.s.set(|s| s.set.big = on),
            Cmd::Local(add) => self.open_local(add),
            Cmd::Ended(src) if src == self.source => self.advance(),
            Cmd::Failed(src) if src == self.source => {
                self.s.notice("This file could not be played");
                self.skip_bad("None of these files could be played.");
            }
            Cmd::Ended(_) | Cmd::Failed(_) => {}
            Cmd::Eq(g) => {
                self.s.mixer.set_eq(g);
                self.s.set(|s| s.set.eq = g);
            }
            Cmd::Fx(w, r) => {
                self.s.mixer.set_fx(w, r);
                self.s.set(|s| (s.set.width, s.set.room) = (w, r));
            }
            Cmd::Sleep(t) => {
                self.s.mixer.set_fade(1.0);
                self.s.set(|s| s.sleep = t);
            }
            Cmd::Lang(l) => self.s.set(|s| s.set.lang = l),
            Cmd::Discord(on, id) => self.s.set(|s| (s.set.discord, s.set.discord_id) = (on, id)),
            Cmd::Year => {
                let s = self.s.clone();
                tokio::task::spawn_blocking(move || {
                    let y = if s.demo { demo::year() } else { crate::store::this_year() };
                    s.set(|st| st.year = Some(y));
                });
            }
        }
    }

    fn play_at(&mut self, i: usize) {
        if i >= self.queue.len() {
            return;
        }
        let shuffle = self.s.state.lock().unwrap().shuffle;
        self.reorder(i, shuffle);
        self.failures = 0;
        self.stalls = 0;
        self.queued = None;
        self.load(self.dec, 0);
    }

    /// Rebuild the play order with queue item `cur` current.
    fn reorder(&mut self, cur: usize, shuffle: bool) {
        self.changes += 1;
        self.added = 0;
        self.order = (0..self.queue.len()).collect();
        self.dec = cur;
        if shuffle {
            let mut r = dice();
            self.order.swap(0, cur);
            for i in (2..self.order.len()).rev() {
                r ^= r << 13;
                r ^= r >> 7;
                r ^= r << 17;
                self.order.swap(i, 1 + (r % i as u64) as usize);
            }
            self.dec = 0;
        }
    }

    fn play_next(&mut self, uri: String) {
        if self.heard.is_none() || self.order.is_empty() {
            self.queue = Arc::new(vec![uri]);
            return self.play_at(0);
        }
        // What is already being decoded, or handed to Soloist, stays in front of it.
        let after = self.queued.filter(|q| *q > self.dec).unwrap_or(self.dec);
        self.insert(after, uri.clone());
        self.say("Playing next:", &uri);
    }

    fn enqueue(&mut self, uri: String) {
        if self.heard.is_none() || self.order.is_empty() {
            return self.play_next(uri);
        }
        let after = self.queued.unwrap_or(0).max(self.dec).max(self.added).min(self.order.len() - 1);
        self.insert(after, uri.clone());
        self.say("Added to queue:", &uri);
    }

    /// Put a song into the play order, behind the one at `after`.
    fn insert(&mut self, after: usize, uri: String) {
        let at = self.order[after] + 1;
        Arc::make_mut(&mut self.queue).insert(at, uri);
        self.order.iter_mut().filter(|o| **o >= at).for_each(|o| *o += 1);
        self.order.insert(after + 1, at);
        self.added = if self.added > after { self.added + 1 } else { after + 1 };
        self.changes += 1;
    }

    fn say(&self, what: &'static str, uri: &str) {
        self.s.set(|s| {
            let name = s.meta.get(uri).map_or("", |m| m.name.as_str());
            s.notice = format!("{} {name}", crate::i18n::tr(s.set.lang, what));
        });
    }

    /// Keep the list of what is coming up in step with the play order.
    fn show_next(&mut self) {
        let round = self.s.state.lock().unwrap().repeat == Repeat::All;
        let now = (self.heard, self.changes, round);
        if self.shown == now {
            return;
        }
        self.shown = now;
        let (h, n) = (self.heard.map_or(0, |h| h + 1), self.order.len());
        let until = if round && h > 0 { h + n.saturating_sub(1) } else { n };
        let next = (h..until).take(100).filter_map(|p| self.uri(p % n).cloned()).collect();
        self.s.set(|s| s.next = Arc::new(next));
    }

    fn like(&mut self, uri: String, on: bool) {
        let mark = |s: &mut State, uri: &str, on: bool| {
            if let Some(l) = &mut s.likes {
                let k = likes::key(uri);
                if on { l.insert(k) } else { l.remove(&k) };
            }
        };
        self.s.set(|s| {
            mark(s, &uri, on);
            s.notice = crate::i18n::tr(s.set.lang, if on { "Saved to Liked Songs" } else { "Removed from Liked Songs" }).into();
        });
        let Some(session) = self.session.clone().filter(|_| !self.demo) else { return };
        let s = self.s.clone();
        tokio::spawn(async move {
            if let Err(e) = likes::save(&session, likes::SONGS, &uri, on).await {
                log::warn!("could not change Liked Songs: {e}");
                s.set(|s| {
                    mark(s, &uri, !on);
                    s.notice = crate::i18n::tr(s.set.lang, "Spotify did not accept this change to your Liked Songs.").into();
                });
            }
        });
    }

    fn uri(&self, pos: usize) -> Option<&String> {
        self.queue.get(*self.order.get(pos)?)
    }

    /// Jump straight to a track: drops what is buffered so it reacts at once.
    fn load(&mut self, pos: usize, ms: u32) {
        let Some(uri) = self.uri(pos).cloned() else { return };
        self.dec = pos;
        self.loaded = std::time::Instant::now();
        (self.dry, self.done, self.sounding) = (None, false, false);
        logfile::refusal(); // an older song's
        log::info!("loading {} at {ms} ms", if uri.starts_with("file:") { "a local file" } else { &uri });
        let set = self.s.state.lock().unwrap().set.solo;
        if set && uri.starts_with("spotify:") {
            return self.load_solo(pos, uri, ms);
        }
        if std::mem::take(&mut self.solo_active) {
            self.tell("pause", json!({}));
        }
        let src = self.source_for(&uri);
        self.s.mixer.cut(pos, ms, src);
        self.s.mixer.pause(false);
        self.s.set(|s| s.playing = true);
        self.decode(&uri, ms, src);
    }

    fn start_solo(&mut self) {
        self.solo = Some(soloist::start(self.s.clone(), self.tx.clone()));
    }

    fn tell(&self, name: &str, extra: serde_json::Value) {
        if let Some(h) = &self.solo && (self.solo_here || matches!(name, "activate" | "play")) {
            h.send(name, extra);
        }
    }

    /// Play through Soloist: it makes the sound, the mixer only keeps time.
    fn load_solo(&mut self, pos: usize, uri: String, ms: u32) {
        if let Some(p) = &self.player {
            p.stop();
        }
        self.s.mixer.cut(pos, ms, 0);
        self.s.mixer.external(pos, ms, false);
        let ready = self.s.state.lock().unwrap().solo == Solo::Ready;
        self.resume = !ready;
        self.solo_active = true;
        self.s.set(|s| {
            s.playing = ready;
            if !ready {
                s.refused = true; // brings up what is left to do
            }
        });
        if !ready {
            return;
        }
        self.pending = true;
        self.again = false;
        if !self.solo_here {
            self.queued = None;
            self.tell("activate", json!({}));
        }
        if self.queued.take() == Some(pos) && ms == 0 {
            self.tell("skip_next", json!({}));
        } else {
            self.tell("play", json!({ "uri": uri }));
            if ms > 0 {
                self.tell("seek", json!({ "position_ms": ms }));
            }
        }
    }

    /// Stop playing but stay on this song.
    fn stop_here(&mut self) {
        let (item, ms) = self.s.mixer.position().unwrap_or((self.dec, 0));
        if self.solo_active {
            self.tell("pause", json!({}));
            self.s.mixer.external(item, ms, false);
        } else {
            self.s.mixer.pause(true);
        }
        self.s.set(|s| s.playing = false);
    }

    fn solo_event(&mut self, e: Ev) {
        if let Ev::Status(st) = &e {
            let was = self.s.state.lock().unwrap().solo.clone();
            if !matches!(st, Solo::Downloading(_)) {
                log::info!("soloist is {st:?}");
            }
            self.s.set(|s| {
                s.solo = st.clone();
                if *st == Solo::Ready && was != Solo::Ready {
                    s.refused = false;
                    s.notice = "Connected to Spotify's player".into();
                }
            });
            if *st == Solo::Ready && std::mem::take(&mut self.resume) {
                self.load(self.dec, 0);
            } else if *st != Solo::Ready && self.solo_active {
                let (item, ms) = self.s.mixer.position().unwrap_or((self.dec, 0));
                self.s.mixer.external(item, ms, false);
                self.s.set(|s| s.playing = false);
            }
            return;
        }
        if let Ev::Active(on) = e {
            let left = self.solo_here && !on;
            self.solo_here = on;
            self.told_volume = -1.0;
            if left && self.solo_active && !self.pending {
                let (item, ms) = self.s.mixer.position().unwrap_or((self.dec, 0));
                self.s.mixer.external(item, ms, false);
                self.s.set(|s| {
                    s.playing = false;
                    s.notice = "Spotify is now playing on another device".into();
                });
            }
            return;
        }
        if !self.solo_active || !(self.solo_here || matches!(e, Ev::Error(_))) {
            return;
        }
        // Until the song asked for shows up, news is still about the one before it.
        let (item, at) = self.s.mixer.position().unwrap_or((self.dec, 0));
        let dur = self.uri(self.dec).and_then(|u| self.s.state.lock().unwrap().meta.get(u).map(|m| m.ms)).unwrap_or(0);
        let near_end = dur > 0 && at + 5000 > dur;
        match e {
            Ev::Track(u) if self.uri(self.dec) == Some(&u) => self.pending = false,
            Ev::Track(_) if self.pending => {}
            Ev::Track(u) => {
                if let Some(q) = self.queued.filter(|q| self.uri(*q) == Some(&u)) {
                    self.queued = None;
                    self.dec = q;
                    self.s.mixer.external(q, 0, true);
                } else if near_end {
                    // Spotify moved on by itself; keep to this queue instead.
                    self.queued = None;
                    match self.following() {
                        Some(n) => self.load(n, 0),
                        None => self.stop_here(),
                    }
                } else {
                    // Something else was chosen from the phone or the Spotify app: follow along.
                    (self.queue, self.order, self.dec) = (Arc::new(vec![u]), vec![0], 0);
                    (self.heard, self.queued) = (None, None);
                    self.changes += 1;
                    self.s.mixer.external(0, 0, true);
                }
            }
            Ev::Playing(on) if !self.pending || on => {
                self.s.mixer.external(item, at, on && !self.pending);
                self.s.set(|s| s.playing = on);
            }
            Ev::Pos { ms, age, moving } if !self.pending => {
                // The same song started over: it was queued behind itself to repeat.
                if ms < 3000 && near_end {
                    self.queued = None;
                }
                let on = self.s.state.lock().unwrap().playing;
                self.s.mixer.external(self.dec, ms + if moving { age } else { 0 }, moving && on);
            }
            Ev::Idle if !self.pending => {
                self.s.mixer.external(item, at, false);
                self.s.set(|s| s.playing = false);
            }
            Ev::Error(m) => {
                log::warn!("soloist: {m}");
                self.s.notice(format!("Spotify's player: {m}"));
            }
            _ => {}
        }
    }

    /// Ten times a second while Soloist plays: volume, and the next song shortly before it is due.
    fn solo_tick(&mut self) {
        let (vol, playing, sleep) = {
            let s = self.s.state.lock().unwrap();
            (s.set.volume, s.playing, s.sleep)
        };
        if self.pending {
            let t = self.loaded.elapsed().as_secs();
            if t >= 4 && !self.again {
                // It may not have been the active device yet when first asked.
                self.again = true;
                if let Some(u) = self.uri(self.dec).cloned() {
                    self.tell("play", json!({ "uri": u }));
                }
            } else if t >= 12 {
                self.pending = false;
                self.stop_here();
                self.s.notice("Spotify's player did not start this song. Press play to try again.");
            }
        }
        let left = match sleep {
            Sleep::Until(t) => (t.saturating_duration_since(std::time::Instant::now()).as_secs_f32() / 10.0).min(1.0),
            _ => 1.0,
        };
        let v = (vol * left * 100.0).round();
        if self.told_volume != v && self.solo_here {
            self.told_volume = v;
            self.tell("set_volume", json!({ "volume": v as u32 }));
        }
        let Some((_, at)) = self.s.mixer.position() else { return };
        let dur = self.uri(self.dec).and_then(|u| self.s.state.lock().unwrap().meta.get(u).map(|m| m.ms)).unwrap_or(0);
        if playing && !self.pending && self.queued.is_none() && dur > 0 && at + 12_000 > dur && at + 1500 < dur
            && let Some(n) = self.following()
            && let Some(u) = self.uri(n).cloned()
        {
            self.need(u.clone());
            self.queued = Some(n);
            self.tell("add_to_queue", json!({ "uri": u }));
        }
    }

    /// Fill the home screen: recent songs, a daily handful of likes, and mixes around them.
    fn home(&mut self, user: String) {
        let (Some(session), s) = (self.session.clone(), self.s.clone()) else { return };
        tokio::spawn(async move {
            let recent = tokio::task::spawn_blocking(|| crate::store::recent(24)).await.unwrap_or_default();
            s.set(|st| st.home.recent = recent.clone());
            let likes = match songs(&session, &format!("spotify:user:{user}:collection")).await {
                Ok(l) => l,
                Err(e) => return log::warn!("liked songs: {e}"),
            };
            s.set(|st| st.likes = Some(likes.iter().map(|u| likes::key(u)).collect()));
            let day = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400);
            let picks = daily(&likes, 24, day);
            let seeds = recent.iter().filter(|u| u.starts_with("spotify:track:")).take(3).chain(picks.iter().rev());
            let mut mixes: Vec<String> = vec![];
            for u in seeds {
                if mixes.len() < 12 && !mixes.contains(u) {
                    mixes.push(u.clone());
                }
            }
            s.set(|st| {
                st.home.picks = Arc::new(picks);
                st.home.mixes = mixes;
            });
        });
    }

    fn thumb(&self, id: String) {
        let (s, sem) = (self.s.clone(), self.fetches.clone());
        let session = self.session.clone();
        let demo = self.demo;
        tokio::spawn(async move {
            let _permit = sem.acquire().await;
            let px = if demo {
                let i = id.clone();
                tokio::task::spawn_blocking(move || demo::thumb(&i)).await.ok().flatten()
            } else if let Some(p) = id.strip_prefix("file:").map(String::from) {
                tokio::task::spawn_blocking(move || local::thumb(&p)).await.ok().flatten()
            } else if let Some(ses) = session {
                covers::load(&ses, &id).await
            } else {
                None
            };
            s.set(|st| st.thumbs.push((id, px)));
        });
    }

    fn source_for(&mut self, uri: &str) -> u64 {
        if uri.starts_with("spotify:") {
            return 0;
        }
        self.source += 1;
        self.source
    }

    fn decode(&self, uri: &str, ms: u32, src: u64) {
        let file = uri.strip_prefix("file:");
        if src > 0 && let Some(p) = &self.player {
            p.stop();
        }
        if let Some(f) = file {
            local::decode(self.s.clone(), self.tx.clone(), f.into(), ms, src);
        } else if self.demo {
            demo::decode(self.s.clone(), self.tx.clone(), uri, ms, src);
        } else if let (Some(p), Ok(u)) = (&self.player, SpotifyUri::from_uri(uri)) {
            p.load(u, true, ms);
        }
    }

    fn open_local(&mut self, add: Vec<PathBuf>) {
        use std::sync::atomic::Ordering::SeqCst;
        self.open_seq.fetch_add(1, SeqCst);
        self.s.set(|s| {
            for p in add {
                if !s.set.folders.contains(&p) {
                    s.set.folders.push(p);
                }
            }
            s.title = "Local files".into();
            s.uri.clear();
            s.list = Arc::default();
            s.loading = true;
        });
        let (s, cur) = (self.s.clone(), self.open_seq.clone());
        let seq = cur.load(SeqCst);
        tokio::task::spawn_blocking(move || {
            let mut roots = s.state.lock().unwrap().set.folders.clone();
            roots.extend(local::music_dir());
            let list = local::scan(&roots);
            if cur.load(SeqCst) == seq {
                s.set(|st| {
                    st.loading = false;
                    st.list = Arc::new(list);
                });
            }
        });
    }

    fn skip_bad(&mut self, why: &str) {
        self.failures += 1;
        if self.following().is_none() {
            self.s.set(|s| s.playing = false);
        } else if self.failures > 3 {
            self.s.set(|s| {
                s.playing = false;
                s.notice = why.into();
            });
        } else {
            self.advance();
        }
    }

    fn following(&self) -> Option<usize> {
        let st = self.s.state.lock().unwrap();
        if st.sleep == Sleep::EndOfSong {
            return None;
        }
        match st.repeat {
            Repeat::One => Some(self.dec),
            _ if self.dec + 1 < self.order.len() => Some(self.dec + 1),
            Repeat::All if !self.order.is_empty() => Some(0),
            _ => None,
        }
    }

    /// The decoder is done with its track: line the next one up behind the buffered tail.
    fn advance(&mut self) {
        let Some(next) = self.following() else {
            self.done = true;
            return self.s.mixer.finish();
        };
        let (a, b) = (self.uri(self.dec).cloned(), self.uri(next).cloned());
        let (Some(a), Some(b)) = (a, b) else { return };
        let fade = {
            let st = self.s.state.lock().unwrap();
            // Neighbours on one album are usually mastered to run into each other.
            let album = |u| st.meta.get(u).map(|m| m.album.clone());
            st.set.crossfade && a != b && (album(&a).is_none() || album(&a) != album(&b))
        };
        let src = self.source_for(&b);
        self.s.mixer.boundary(next, fade, src);
        self.dec = next;
        self.decode(&b, 0, src);
    }

    fn event(&mut self, e: PlayerEvent) {
        let current = |id: &SpotifyUri| id.to_uri().ok().as_ref() == self.uri(self.dec);
        match e {
            PlayerEvent::Playing { track_id, .. } if current(&track_id) => {
                self.failures = 0;
                self.played = true;
                log::info!("Spotify started sending after {} ms", self.loaded.elapsed().as_millis());
            }
            PlayerEvent::TimeToPreloadNextTrack { track_id, .. } if current(&track_id) => {
                if let Some(u) = self.following().and_then(|n| self.uri(n)).cloned() {
                    self.need(u.clone());
                    if let (Some(p), Ok(u)) = (&self.player, SpotifyUri::from_uri(&u)) {
                        p.preload(u);
                    }
                }
            }
            PlayerEvent::EndOfTrack { track_id, .. } if current(&track_id) => {
                // A broken download also ends a song: that is not its end.
                let ms = self.s.state.lock().unwrap().meta.get(self.uri(self.dec).unwrap()).map_or(0, |m| m.ms);
                match self.s.mixer.decoded(self.dec) {
                    Some(got) if ms > 0 && got + 8000 < ms => self.stalled(&format!("the song broke off at {got} of {ms} ms")),
                    _ => self.advance(),
                }
            }
            PlayerEvent::Unavailable { track_id, .. } if current(&track_id) && !self.solo_active => {
                let code = logfile::refusal();
                log::warn!("could not play {:?}: refusal {code:?}, try {}", self.uri(self.dec), self.failures + 1);
                // Reason 1 lasts for some accounts, so check once more and stop; others tend to pass.
                let tries = if code == Some(1) { 1 } else { 3 };
                if self.failures < tries && self.heard.is_none_or(|h| h == self.dec) {
                    self.failures += 1;
                    let (tx, pos, uri) = (self.tx.clone(), self.dec, self.uri(self.dec).cloned().unwrap_or_default());
                    let wait = Duration::from_millis(700 * self.failures as u64);
                    tokio::spawn(async move {
                        tokio::time::sleep(wait).await;
                        let _ = tx.send(Cmd::Retry(pos, uri));
                    });
                } else if code.is_some() && !self.played {
                    self.silent();
                } else {
                    self.failures = self.failures.saturating_sub(tries);
                    self.skip_bad("Spotify is not sending these songs right now. Details are in lowglow.log.")
                }
            }
            _ => {}
        }
    }

    async fn tick(&mut self) {
        let dt = self.ticked.elapsed();
        self.ticked = std::time::Instant::now();
        self.background(dt);
        if let Some(s) = &mut self.sound {
            s.check();
        }
        if self.retry_at <= std::time::Instant::now()
            && self.session.as_ref().is_some_and(|s| s.is_invalid())
            && let Some(c) = self.cache.as_ref().and_then(|c| c.credentials())
        {
            self.retry_at = std::time::Instant::now() + Duration::from_secs(5);
            self.connect(c).await;
        }
        if self.solo_active {
            self.solo_tick();
        } else if !self.played && logfile::barred() && self.waiting() {
            // Trying again never helps with this one.
            log::warn!("Spotify refuses this account through the built-in player");
            self.silent();
        } else if self.waiting() {
            let since = *self.dry.get_or_insert_with(std::time::Instant::now);
            // Starting may take a while on a slow connection; running dry in mid-song should not.
            let begun = self.s.mixer.position().is_some_and(|p| p.0 == self.dec) && self.sounding;
            if since.elapsed().as_secs() >= if begun { 3 } else { 12 } {
                self.stalled(if begun { "ran out of music" } else { "no music came" });
            }
        } else {
            if self.dry.take().is_some() || self.loaded.elapsed().as_secs() < 1 {
                self.sounding = !self.s.mixer.dry();
            }
            if self.stalls > 0 && self.loaded.elapsed().as_secs() > 20 {
                self.stalls = 0;
            }
        }
        let pos = self.s.mixer.position();
        if let Some((item, ms)) = pos {
            let changed = self.heard != Some(item)
                || self.uri(item) != self.s.state.lock().unwrap().now.as_ref().map(|n| &n.0);
            if changed && let Some(u) = self.uri(item).cloned() {
                // The next song may already have been queued when "end of song" was chosen.
                let flows_on = self.heard.is_some_and(|h| h != item) && ms < 1000;
                if flows_on && self.s.state.lock().unwrap().sleep == Sleep::EndOfSong {
                    self.rest();
                }
                self.heard = Some(item);
                self.now_playing(u);
            }
            let end = {
                let s = self.s.state.lock().unwrap();
                s.playing && (self.done || s.now.as_ref().is_some_and(|n| n.1.ms > 0 && ms + 1500 > n.1.ms))
            };
            if end && !self.solo_active && self.s.mixer.drained() && self.following().is_none() {
                self.s.set(|s| {
                    s.playing = false;
                    if s.sleep == Sleep::EndOfSong {
                        s.sleep = Sleep::Off;
                    }
                });
            }
        }
        self.show_next();
    }

    /// A Spotify song should be sounding but nothing has arrived.
    fn waiting(&self) -> bool {
        self.uri(self.dec).is_some_and(|u| u.starts_with("spotify:")) && !self.done && self.s.state.lock().unwrap().playing && self.s.mixer.dry()
    }

    /// Music stopped arriving: ask for the song again from here, and give up after a few times.
    fn stalled(&mut self, why: &str) {
        self.stalls += 1;
        let sounded = self.s.mixer.position();
        log::warn!("{why}; attempt {}, heard {sounded:?}, session lost: {}", self.stalls, self.session.as_ref().is_none_or(|s| s.is_invalid()));
        if self.stalls > 3 {
            return self.silent();
        }
        self.s.notice("The music stopped arriving. Trying again…");
        let ms = sounded.filter(|p| p.0 == self.dec).map_or(0, |p| p.1);
        self.load(self.dec, ms);
    }

    /// The built-in player gets nothing from Spotify: stop, and offer Spotify's own.
    fn silent(&mut self) {
        self.failures = 0;
        self.stalls = 0;
        self.resume = true;
        if let Some(p) = &self.player {
            p.stop();
        }
        self.s.mixer.pause(true);
        self.s.set(|s| (s.playing, s.refused) = (false, true));
    }

    /// Stop for the night.
    fn rest(&mut self) {
        self.stop_here();
        self.s.set(|s| s.sleep = Sleep::Off);
    }

    /// Ten times a second: sleep timer, listening log, settings file and Discord.
    fn background(&mut self, dt: Duration) {
        let (sleep, set, playing, now) = {
            let s = self.s.state.lock().unwrap();
            (s.sleep, s.set.clone(), s.playing, s.now.clone())
        };
        if let Sleep::Until(t) = sleep {
            let left = t.saturating_duration_since(std::time::Instant::now()).as_secs_f32();
            self.s.mixer.set_fade(left / 10.0);
            if left == 0.0 {
                self.rest();
                let s = self.s.clone();
                // Once the pause has settled, the next play starts at full volume.
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    s.mixer.set_fade(1.0);
                });
            }
        }
        if self.demo {
            return;
        }
        if let Some((uri, m)) = &now {
            let mut l = self.s.listen.lock().unwrap();
            if l.uri != *uri {
                l.flush();
                l.uri = uri.clone();
            }
            (l.name, l.artist, l.dur) = (m.name.clone(), m.artist.clone(), m.ms);
            if playing {
                l.ms += dt.as_millis().min(1000) as u32;
            }
        }
        if set != self.saved && self.save_at.elapsed().as_secs() >= 2 {
            set.save();
            self.saved = set.clone();
            self.save_at = std::time::Instant::now();
        }
        let id = set.discord_id.trim();
        if !set.discord || id.is_empty() {
            (self.discord, self.told) = (None, None);
            return;
        }
        if self.discord.as_ref().is_none_or(|d| d.0 != id) {
            self.discord = Some((id.into(), discord::start(id.into())));
            self.told = None;
        }
        if let (Some((_, tx)), Some((uri, m))) = (&self.discord, &now)
            && m.ms > 0
        {
            let key = Some((uri.clone(), playing, true));
            if key != self.told {
                self.told = key;
                let pos = self.s.mixer.position().map_or(0, |p| p.1);
                let _ = tx.send(playing.then(|| discord::Song {
                    name: m.name.clone(),
                    artist: m.artist.clone(),
                    album: m.album.clone(),
                    cover: m.cover.clone(),
                    pos,
                    ms: m.ms,
                }));
            }
        }
    }

    fn now_playing(&self, uri: String) {
        self.s.set(|s| {
            let l = &mut s.home.recent;
            l.retain(|u| *u != uri);
            l.insert(0, uri.clone());
            l.truncate(24);
        });
        if let Some(path) = uri.strip_prefix("file:").map(String::from) {
            self.s.set(|s| {
                s.now = Some((uri.clone(), s.meta.get(&uri).cloned().unwrap_or_default()));
                s.lyrics = Arc::default();
            });
            let s = self.s.clone();
            tokio::task::spawn_blocking(move || {
                let m = Arc::new(local::meta(&path));
                let (art, lyrics) = local::extras(&path, m.ms);
                s.set(|st| {
                    st.meta.insert(uri.clone(), m.clone());
                    if st.now.as_ref().is_some_and(|n| n.0 == uri) {
                        st.now = Some((uri, m));
                        st.lyrics = Arc::new(lyrics);
                        let (c, p) = art.unwrap_or((Cover { w: 0, h: 0, rgba: vec![] }, demo::PALETTE));
                        (st.cover, st.palette) = (Some(c), p);
                    }
                });
            });
            return;
        }
        if self.demo {
            return self.s.set(|s| demo::now(s, &uri));
        }
        let Some(session) = self.session.clone() else { return };
        self.s.set(|s| {
            let m = s.meta.get(&uri).cloned().unwrap_or_default();
            s.now = Some((uri.clone(), m));
            s.lyrics = Arc::default();
        });
        let s = self.s.clone();
        tokio::spawn(async move {
            let known = s.state.lock().unwrap().meta.get(&uri).filter(|m| m.ms > 0).cloned();
            let m = match known {
                Some(m) => m,
                None => match meta(&session, &uri).await {
                    Ok(m) => Arc::new(m),
                    Err(_) => return,
                },
            };
            let is_now = |st: &State| st.now.as_ref().is_some_and(|n| n.0 == uri);
            s.set(|st| {
                st.meta.insert(uri.clone(), m.clone());
                if is_now(st) {
                    st.now = Some((uri.clone(), m.clone()));
                }
            });
            let (cover, lyrics) = tokio::join!(cover(&m.cover), lyrics(&session, &uri, &m));
            s.set(|st| {
                if is_now(st) {
                    if let Ok((c, p)) = cover {
                        st.cover = Some(c);
                        st.palette = p;
                    }
                    st.lyrics = Arc::new(lyrics);
                }
            });
        });
    }

    fn need(&self, uri: String) {
        let path = uri.strip_prefix("file:").map(String::from);
        let session = self.session.clone();
        if path.is_none() && session.is_none() {
            return;
        }
        {
            let mut st = self.s.state.lock().unwrap();
            if st.meta.contains_key(&uri) {
                return;
            }
            st.meta.insert(uri.clone(), Arc::default()); // marks it as requested
        }
        let (s, sem) = (self.s.clone(), self.fetches.clone());
        tokio::spawn(async move {
            let _permit = sem.acquire().await;
            let r = match (path, session) {
                (Some(p), _) => tokio::task::spawn_blocking(move || local::meta(&p)).await.map_err(|e| e.into()),
                (_, Some(s)) => meta(&s, &uri).await,
                _ => return,
            };
            s.set(|st| match r {
                Ok(m) => {
                    st.meta.insert(uri, Arc::new(m));
                }
                // Keep an entry, or the visible row would ask again every frame.
                Err(_) => {
                    st.meta.insert(uri, Arc::new(Meta { name: "Unavailable".into(), ..Default::default() }));
                }
            });
        });
    }
}

// ---- Spotify requests -----------------------------------------------------------------------

/// A pasted Spotify link or URI, as a URI.
pub fn link(q: &str) -> Option<String> {
    let path = match q.split_once("open.spotify.com/") {
        Some((_, p)) => p.split(['?', '#']).next()?.replace('/', ":"),
        None => q.strip_prefix("spotify:")?.to_string(),
    };
    let mut p = path.split(':').filter(|s| !s.starts_with("intl-"));
    let (kind, id) = (p.next()?, p.next()?);
    let ok = ["track", "album", "artist", "playlist"].contains(&kind) && id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then(|| format!("spotify:{kind}:{id}"))
}

fn encode(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b' ' => "+".into(),
            b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Each playlist's address, name and picture.
async fn playlists(s: &Session) -> Res<Vec<(String, String, String)>> {
    let l = SelectedListContent::parse_from_bytes(&s.spclient().get_rootlist(0, Some(500)).await?)?;
    let c = l.contents.get_or_default();
    Ok(c.items
        .iter()
        .zip(&c.meta_items)
        .filter(|(i, _)| i.uri().contains(":playlist:"))
        .map(|(i, m)| {
            let a = m.attributes.get_or_default();
            let art = covers::art_id(a.picture(), a.picture_size.iter().map(|p| (p.target_name(), p.url())));
            let name = a.name().trim();
            let name = if name.is_empty() { "Untitled" } else { name };
            (i.uri().to_string(), name.to_string(), art.unwrap_or_else(|| format!("pl:{}", i.uri())))
        })
        .collect())
}

/// The songs of a list. For a playlist, also says whose it is.
async fn tracks(s: &Session, uri: &str, owner: &mut String) -> Res<Vec<String>> {
    if uri.contains(":playlist:") {
        let p = Playlist::get(s, &SpotifyUri::from_uri(uri)?).await?;
        if let SpotifyUri::Playlist { user: Some(u), .. } = &p.id {
            owner.clone_from(u);
        }
        return Ok(p
            .tracks()
            .filter_map(|t| t.to_uri().ok())
            .filter(|u| u.starts_with("spotify:track:"))
            .take(MAX_TRACKS)
            .collect());
    }
    let ctx = s.spclient().get_context(uri).await?;
    let mut out: Vec<String> = vec![];
    for p in &ctx.pages {
        out.extend(p.tracks.iter().filter_map(|t| t.uri.clone()));
        let mut next = p.next_page_url.clone().or(p.page_url.clone().filter(|_| p.tracks.is_empty()));
        while let Some(u) = next.take().filter(|u| !u.is_empty() && out.len() < MAX_TRACKS) {
            let v: serde_json::Value = serde_json::from_slice(&s.spclient().get_next_page(&u).await?)?;
            let got = v["tracks"].as_array().cloned().unwrap_or_default();
            out.extend(got.iter().filter_map(|t| t["uri"].as_str().map(str::to_string)));
            next = v["next_page_url"].as_str().or(v["nextPageUrl"].as_str()).map(str::to_string);
        }
    }
    out.iter_mut().for_each(|u| {
        if let Some(i) = u.find('?') {
            u.truncate(i)
        }
    });
    out.retain(|u| u.starts_with("spotify:track:"));
    Ok(out)
}

pub async fn meta(s: &Session, uri: &str) -> Res<Meta> {
    let t = Track::get(s, &SpotifyUri::from_uri(uri)?).await?;
    let covers = if t.album.covers.is_empty() { &t.album.cover_group } else { &t.album.covers };
    // About 300 pixels wide: plenty for a small picture.
    let small = covers.iter().min_by_key(|i| i.width.abs_diff(300)).and_then(|i| i.id.to_base16().ok());
    let cover = covers.iter().max_by_key(|i| i.width).and_then(|i| i.id.to_base16().ok()).unwrap_or_default();
    Ok(Meta {
        artist: t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
        artists: t.artists.iter().filter_map(|a| Some((a.name.clone(), a.id.to_uri().ok()?))).collect(),
        name: t.name,
        album: t.album.name,
        ms: t.duration.max(0) as u32,
        cover,
        thumb: small.map_or(String::new(), |s| format!("img:{s}")),
    })
}

/// The songs behind any address Spotify can list.
pub async fn songs(s: &Session, uri: &str) -> Res<Vec<String>> {
    tracks(s, uri, &mut String::new()).await
}

/// Any number but zero.
fn dice() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1
}

/// `n` songs that stay the same for a day and differ the next.
fn daily(l: &[String], n: usize, day: u64) -> Vec<String> {
    let mut l = l.to_vec();
    let mut r = day.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for i in (1..l.len()).rev() {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        l.swap(i, (r % (i as u64 + 1)) as usize);
    }
    l.truncate(n);
    l
}

pub fn browse(url: &str) {
    let r = if cfg!(windows) {
        std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn()
    } else {
        std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(url).spawn()
    };
    if let Err(e) = r {
        log::warn!("browser: {e}");
    }
}

async fn cover(id: &str) -> Res<(Cover, [[f32; 3]; 3])> {
    if id.is_empty() {
        return Err("no cover".into());
    }
    let b = covers::bytes(id, &format!("https://i.scdn.co/image/{id}")).await.ok_or("no cover")?;
    let img = image::load_from_memory(&b)?.to_rgba8();
    let p = palette(&img);
    Ok((Cover { w: img.width(), h: img.height(), rgba: img.into_raw() }, p))
}

/// Three vivid, distinct colours: a hue histogram weighted by saturation and brightness.
pub fn palette(img: &image::RgbaImage) -> [[f32; 3]; 3] {
    let mut bins = [[0f32; 4]; 24];
    let (mut grey, mut n) = ([0f32; 3], 0f32);
    let step = (img.width() / 64).max(1) as usize;
    for p in img.pixels().step_by(step * 3) {
        let c = [0, 1, 2].map(|i| p[i] as f32 / 255.0);
        let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
        (0..3).for_each(|i| grey[i] += c[i]);
        n += 1.0;
        let d = mx - mn;
        if d < 0.08 {
            continue;
        }
        let h = if mx == c[0] {
            ((c[1] - c[2]) / d).rem_euclid(6.0)
        } else if mx == c[1] {
            (c[2] - c[0]) / d + 2.0
        } else {
            (c[0] - c[1]) / d + 4.0
        };
        let b = &mut bins[(h * 4.0) as usize % 24];
        let w = d * d / mx.max(0.1) * mx;
        (0..3).for_each(|i| b[i] += c[i] * w);
        b[3] += w;
    }
    let mut out = [[0f32; 3]; 3];
    let mut used: Vec<usize> = vec![];
    for (k, slot) in out.iter_mut().enumerate() {
        let far = |i: usize| used.iter().all(|&u| { let d = i.abs_diff(u); d.min(24 - d) >= 3 });
        let best = (0..24).filter(|&i| far(i)).max_by(|&a, &b| bins[a][3].total_cmp(&bins[b][3]));
        *slot = match best {
            Some(i) if bins[i][3] > n * 0.002 => {
                used.push(i);
                let c = [0, 1, 2].map(|j| bins[i][j] / bins[i][3]);
                let mx = c[0].max(c[1]).max(c[2]).max(0.01);
                c.map(|v| v * (0.85 / mx).max(1.0))
            }
            // Monochrome covers get tints of their own grey rather than invented hues.
            _ => grey.map(|g| (g / n.max(1.0) * (1.3 - k as f32 * 0.35) + 0.12).min(0.9)),
        };
    }
    out
}

async fn lyrics(s: &Session, uri: &str, m: &Meta) -> Vec<Line> {
    let id = uri.rsplit(':').next().and_then(|i| SpotifyId::from_base62(i).ok());
    if let Some(id) = id
        && let Ok(l) = Lyrics::get(s, &id).await
    {
        let raw: Vec<_> = l.lyrics.lines.iter().map(|l| (l.start_time_ms.parse().unwrap_or(0), l.words.clone())).collect();
        if raw.iter().any(|r| r.0 > 0) {
            return time_words(raw, m.ms);
        }
    }
    let q = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}&album_name={}&duration={}",
        encode(&m.name),
        encode(m.artist.split(", ").next().unwrap_or("")),
        encode(&m.album),
        m.ms / 1000
    );
    let Ok(b) = s.spclient().request_url(&q).await else { return vec![] };
    let v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
    time_words(parse_lrc(v["syncedLyrics"].as_str().unwrap_or("")), m.ms)
}

pub fn parse_lrc(s: &str) -> Vec<(u32, String)> {
    s.lines()
        .filter_map(|l| {
            let (t, text) = l.strip_prefix('[')?.split_once(']')?;
            let (m, sec) = t.split_once(':')?;
            let ms = m.parse::<u32>().ok()? as f64 * 60_000.0 + sec.parse::<f64>().ok()? * 1000.0;
            Some((ms.round() as u32, text.trim().to_string()))
        })
        .collect()
}

/// Both sources only time whole lines, so word times are estimated from word length.
pub fn time_words(raw: Vec<(u32, String)>, total: u32) -> Vec<Line> {
    let starts: Vec<u32> = raw.iter().map(|r| r.0).collect();
    raw.into_iter()
        .enumerate()
        .filter(|(_, (_, t))| !t.is_empty() && t != "♪")
        .map(|(i, (start, text))| {
            let next = starts.get(i + 1).copied().unwrap_or(total.max(start + 4000));
            let mut spans = vec![];
            let mut at = 0;
            for w in text.split(' ') {
                if !w.is_empty() {
                    spans.push((at, at + w.len()));
                }
                at += w.len() + 1;
            }
            let weight = |a: usize, b: usize| text[a..b].chars().count() as f32 + 2.0;
            let sum: f32 = spans.iter().map(|s| weight(s.0, s.1)).sum();
            // Singers rarely fill a long gap: cap the pace, leave the rest silent.
            let sung = ((next.saturating_sub(start)) as f32 * 0.92).min(sum * 130.0);
            let mut t = start as f32;
            let words = spans
                .iter()
                .map(|&(a, b)| {
                    let w = (t as u32, a, b);
                    t += sung * weight(a, b) / sum;
                    w
                })
                .collect();
            Line { start, end: t as u32, words, text }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_and_word_timing() {
        let r = parse_lrc("[ti:x]\n[00:01.50] hello big world\n[00:04.00]\n[01:02.25]é ♪ two");
        assert_eq!(r[0], (1500, "hello big world".into()));
        assert_eq!(r.last().unwrap().0, 62_250);
        let l = time_words(r, 70_000);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].words.len(), 3);
        assert!(l[0].end <= 4000 && l[0].words.windows(2).all(|w| w[0].0 < w[1].0));
        let (_, a, b) = l[1].words[0];
        assert_eq!(&l[1].text[a..b], "é");
    }

    #[test]
    fn palette_picks_distinct_hues() {
        let img = image::RgbaImage::from_fn(300, 300, |x, _| {
            image::Rgba(if x < 180 { [200, 30, 40, 255] } else { [30, 60, 210, 255] })
        });
        let p = palette(&img);
        assert!(p[0][0] > p[0][2] && p[1][2] > p[1][0], "{p:?}");
        let grey = palette(&image::RgbaImage::from_pixel(300, 300, image::Rgba([90, 90, 90, 255])));
        assert!((grey[0][0] - grey[0][2]).abs() < 0.01);
    }

    /// An engine whose Soloist is a channel: returns it and what it has been told since.
    fn with_soloist(n: usize) -> (Engine, mpsc::UnboundedReceiver<serde_json::Value>) {
        let set = Settings { solo: true, ..Settings::default() };
        let s = shared(&set, true, Box::new(|| ()));
        let mut e = Engine::new(s.clone(), true, mpsc::unbounded_channel().0);
        let (tx, rx) = mpsc::unbounded_channel();
        e.solo = Some(soloist::Handle(tx));
        e.queue = Arc::new((0..n).map(|i| format!("spotify:track:{i}")).collect());
        s.set(|s| {
            s.solo = Solo::Ready;
            for i in 0..n {
                s.meta.insert(format!("spotify:track:{i}"), Arc::new(Meta { ms: 200_000, ..Default::default() }));
            }
        });
        (e, rx)
    }
    fn told(rx: &mut mpsc::UnboundedReceiver<serde_json::Value>) -> Vec<String> {
        let mut v = vec![];
        while let Ok(c) = rx.try_recv() {
            let name = c["command"].as_str().unwrap();
            if name != "set_volume" {
                v.push(format!("{name} {}", c["uri"].as_str().unwrap_or("")).trim().to_string());
            }
        }
        v
    }
    fn track(i: usize) -> Ev {
        Ev::Track(format!("spotify:track:{i}"))
    }

    #[tokio::test]
    async fn soloist_follows_the_queue() {
        let (mut e, mut rx) = with_soloist(3);
        e.play_at(0);
        assert_eq!(told(&mut rx), ["activate", "play spotify:track:0"]);
        // News about whatever was on before must not count as this song.
        e.solo_event(Ev::Active(true));
        e.solo_event(track(9));
        assert_eq!((e.dec, e.queue.len()), (0, 3));
        e.solo_event(track(0));
        e.solo_event(Ev::Playing(true));
        e.solo_event(Ev::Pos { ms: 100_000, age: 0, moving: true });
        e.solo_tick();
        assert!(told(&mut rx).is_empty() && e.s.state.lock().unwrap().playing);
        // Near the end the next one is lined up, once.
        e.solo_event(Ev::Pos { ms: 192_000, age: 0, moving: true });
        e.solo_tick();
        e.solo_tick();
        assert_eq!(told(&mut rx), ["add_to_queue spotify:track:1"]);
        e.solo_event(track(1));
        assert_eq!((e.dec, e.queued), (1, None));
        assert!(e.s.mixer.position().unwrap().1 < 1000);
        // Skipping by hand asks for the song directly.
        e.load(2, 0);
        assert_eq!(told(&mut rx), ["play spotify:track:2"]);
        e.solo_event(track(2));
        // Spotify carrying on with its own choice after the last song ends playback instead.
        e.solo_event(Ev::Playing(true));
        e.solo_event(Ev::Pos { ms: 199_000, age: 0, moving: true });
        e.solo_tick();
        e.solo_event(track(7));
        assert_eq!(told(&mut rx), ["pause"]);
        assert!(!e.s.state.lock().unwrap().playing);
    }

    #[tokio::test]
    async fn soloist_hands_over_to_the_phone() {
        let (mut e, mut rx) = with_soloist(3);
        e.play_at(1);
        for ev in [Ev::Active(true), track(1), Ev::Playing(true), Ev::Pos { ms: 50_000, age: 0, moving: true }] {
            e.solo_event(ev);
        }
        told(&mut rx);
        // A song picked in the Spotify app is followed.
        e.solo_event(track(8));
        assert_eq!(e.queue[..], ["spotify:track:8".to_string()]);
        // Moved to another device: nothing may be sent that would steer that one.
        e.solo_event(Ev::Active(false));
        assert!(!e.s.state.lock().unwrap().playing);
        e.solo_event(Ev::Playing(true));
        e.solo_tick();
        e.stop_here();
        assert!(told(&mut rx).is_empty() && !e.s.state.lock().unwrap().playing);
        // Play brings it back.
        e.cmd(Cmd::Toggle).await;
        assert_eq!(told(&mut rx), ["activate", "play spotify:track:8"]);
    }

    #[tokio::test]
    async fn lost_music_is_asked_for_again() {
        let (mut e, _rx) = with_soloist(2);
        (e.demo, e.solo) = (false, None);
        e.s.set(|s| (s.set.solo, s.solo) = (false, Solo::Off));
        e.play_at(0);
        // One second arrives, is heard, and then nothing.
        assert!(e.s.mixer.write(0, std::iter::repeat_n([0.1f32; 2], RATE)));
        e.tick().await;
        let mut buf = [[0.0f32; 2]; 256];
        for _ in 0..200 {
            e.s.mixer.read(&mut buf);
        }
        e.tick().await;
        assert!(e.sounding && e.stalls == 0);
        for round in 1..=4 {
            e.dry = Some(std::time::Instant::now() - Duration::from_secs(12));
            e.tick().await;
            if round < 4 {
                // Picks up where it stopped.
                assert_eq!((e.stalls, e.s.mixer.position()), (round, Some((0, 1000))));
            }
        }
        let s = e.s.state.lock().unwrap();
        assert!(s.refused && !s.playing);
    }

    #[tokio::test]
    async fn the_last_song_ends_quietly() {
        let (mut e, _rx) = with_soloist(1);
        (e.demo, e.solo) = (false, None);
        e.s.set(|s| (s.set.solo, s.solo) = (false, Solo::Off));
        e.play_at(0);
        e.advance();
        e.tick().await;
        assert!(e.stalls == 0 && !e.s.state.lock().unwrap().playing);
    }

    #[tokio::test]
    async fn soloist_waits_until_it_is_ready() {
        let (mut e, mut rx) = with_soloist(2);
        e.s.set(|s| s.solo = Solo::Pairing);
        e.play_at(1);
        assert!(told(&mut rx).is_empty() && std::mem::take(&mut e.s.state.lock().unwrap().refused));
        e.solo_event(Ev::Active(true));
        e.solo_event(Ev::Status(Solo::Ready));
        assert_eq!(told(&mut rx), ["play spotify:track:1"]);
        assert!(!e.s.state.lock().unwrap().refused);
    }

    #[tokio::test]
    async fn songs_can_be_put_next() {
        let (mut e, mut rx) = with_soloist(4);
        let next = |e: &mut Engine| {
            e.show_next();
            e.s.state.lock().unwrap().next.iter().map(|u| u.rsplit(':').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        e.solo_here = true;
        e.play_at(1);
        e.pending = false;
        e.heard = Some(1);
        assert_eq!(next(&mut e), ["2", "3"]);
        e.play_next("spotify:track:x".into());
        e.play_next("spotify:track:y".into());
        assert_eq!(next(&mut e), ["y", "x", "2", "3"]);
        // One that Soloist already has comes first.
        e.queued = Some(2);
        e.play_next("spotify:track:z".into());
        assert_eq!(next(&mut e), ["y", "z", "x", "2", "3"]);
        e.s.set(|s| s.repeat = Repeat::All);
        assert_eq!(next(&mut e), ["y", "z", "x", "2", "3", "0"]);
        // The rest keeps its place through shuffling, and nothing is lost.
        told(&mut rx);
        e.cmd(Cmd::Jump(2, "spotify:track:gone".into())).await;
        assert!(told(&mut rx).is_empty());
        e.cmd(Cmd::Jump(2, "spotify:track:x".into())).await;
        assert_eq!(told(&mut rx), ["play spotify:track:x"]);
        e.heard = Some(e.dec);
        e.cmd(Cmd::Shuffle).await;
        e.play_next("spotify:track:w".into());
        let n = next(&mut e);
        assert_eq!((n[0].as_str(), n.len()), ("w", 7));
        let mut o = e.order.clone();
        o.sort();
        assert!(o.into_iter().eq(0..8) && e.uri(e.dec).unwrap() == "spotify:track:x");
        // Added songs line up behind each other; playing one at once keeps them.
        let (mut e, _rx) = with_soloist(3);
        e.solo_here = true;
        e.play_at(0);
        e.heard = Some(0);
        e.enqueue("spotify:track:a".into());
        e.enqueue("spotify:track:b".into());
        e.play_next("spotify:track:c".into());
        e.enqueue("spotify:track:d".into());
        assert_eq!(next(&mut e), ["c", "a", "b", "d", "1", "2"]);
        e.cmd(Cmd::PlayNow("spotify:track:e".into())).await;
        assert_eq!(e.uri(e.dec).unwrap(), "spotify:track:e");
        e.heard = Some(e.dec);
        assert_eq!(next(&mut e), ["c", "a", "b", "d", "1", "2"]);
        // With nothing on, it simply plays.
        let (mut e, mut rx) = with_soloist(0);
        e.play_next("spotify:track:0".into());
        assert_eq!(told(&mut rx), ["activate", "play spotify:track:0"]);
    }

    #[tokio::test]
    async fn following_shows_at_once() {
        let (mut e, _rx) = with_soloist(0);
        let shown = |e: &Engine| e.s.state.lock().unwrap().profile.as_ref().map(|p| (p.mine, p.followers)).unwrap();
        e.cmd(Cmd::Profile("demo0".into())).await;
        assert_eq!(shown(&e), (false, Some(48)));
        for _ in 0..2 {
            e.cmd(Cmd::Follow("demo0".into(), true)).await;
            assert_eq!(shown(&e), (true, Some(49)));
        }
        e.cmd(Cmd::Follow("someone else".into(), false)).await;
        assert_eq!(shown(&e), (true, Some(49)));
        e.cmd(Cmd::Follow("demo0".into(), false)).await;
        assert_eq!(shown(&e), (false, Some(48)));
        let a = "demo:artist:Lowglow Demo";
        e.cmd(Cmd::Artist { uri: a.into(), name: String::new() }).await;
        let mine = |e: &Engine| e.s.state.lock().unwrap().artist.as_ref().unwrap().mine;
        assert!(!mine(&e));
        e.cmd(Cmd::Follow(a.into(), true)).await;
        assert!(mine(&e) && shown(&e).1 == Some(48));
    }

    #[test]
    fn daily_picks_change_by_day() {
        let l: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        assert_eq!(daily(&l, 10, 5), daily(&l, 10, 5));
        assert_ne!(daily(&l, 10, 5), daily(&l, 10, 6));
        assert!(daily(&[], 10, 5).is_empty());
    }

    #[test]
    fn links_become_uris() {
        let id = "4uLU6hMCjMI75M1A2tKUQC";
        assert_eq!(link(&format!("https://open.spotify.com/intl-de/track/{id}?si=x")), Some(format!("spotify:track:{id}")));
        assert_eq!(link(&format!("spotify:album:{id}")), Some(format!("spotify:album:{id}")));
        assert_eq!(link("https://open.spotify.com/track/../../x"), None);
        assert_eq!(link("daft punk"), None);
    }

    #[test]
    fn search_is_escaped() {
        assert_eq!(encode("a b&c/é"), "a+b%26c%2F%C3%A9");
    }
}
