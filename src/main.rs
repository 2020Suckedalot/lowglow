#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod artists;
mod covers;
mod demo;
mod discord;
mod dsp;
mod engine;
mod gfx;
mod i18n;
mod likes;
mod local;
mod logfile;
#[cfg(windows)]
mod media;
mod mixer;
mod people;
mod soloist;
mod store;
mod ui;
mod update;

use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, PossiblyCurrentContext, Version};
use glutin::display::GetGlDisplay;
use glutin::prelude::*;
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId, WindowLevel};

struct App {
    shared: std::sync::Arc<engine::Shared>,
    ui: Option<ui::Ui>,
    parts: Option<ui::Link>,
    win: Option<(Window, Surface<WindowSurface>, PossiblyCurrentContext)>,
    mods: ModifiersState,
    hidden: bool,
    /// Keep animating until then even when nothing is playing.
    awake: Instant,
    next: Instant,
    /// Window size to return to from the mini player.
    full: Option<winit::dpi::PhysicalSize<u32>>,
    dropped: Vec<std::path::PathBuf>,
    #[cfg(windows)]
    media: Option<media::Media>,
    #[cfg(windows)]
    tx: tokio::sync::mpsc::UnboundedSender<engine::Cmd>,
}

impl App {
    fn poke(&mut self) {
        self.awake = Instant::now() + Duration::from_millis(900);
        if let Some((w, ..)) = &self.win {
            w.request_redraw();
        }
    }

    fn open(&mut self, el: &ActiveEventLoop) -> Result<(), Box<dyn std::error::Error>> {
        let attrs = Window::default_attributes()
            .with_title("Lowglow")
            .with_window_icon(icon())
            .with_inner_size(LogicalSize::new(1180.0, 740.0))
            .with_min_inner_size(LogicalSize::new(760.0, 520.0));
        #[cfg(windows)]
        let attrs = winit::platform::windows::WindowAttributesExtWindows::with_taskbar_icon(attrs, icon());
        // No depth, stencil or multisample buffers: they are pure memory cost here.
        let tpl = ConfigTemplateBuilder::new().with_depth_size(0).with_stencil_size(0);
        let (w, cfg) = DisplayBuilder::new().with_window_attributes(Some(attrs)).build(el, tpl, |c| {
            c.min_by_key(|c| c.num_samples() as u32 * 100 + c.depth_size() as u32 + c.stencil_size() as u32).expect("GL config")
        })?;
        let w = w.ok_or("no window")?;
        let d = cfg.display();
        let ctx = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
            .with_profile(GlProfile::Core)
            .build(Some(w.window_handle()?.as_raw()));
        let ctx = unsafe { d.create_context(&cfg, &ctx)? };
        let surf = unsafe { d.create_window_surface(&cfg, &w.build_surface_attributes(Default::default())?)? };
        let ctx = ctx.make_current(&surf)?;
        let _ = surf.set_swap_interval(&ctx, SwapInterval::Wait(NonZeroU32::MIN));
        let gl = unsafe { glow::Context::from_loader_function_cstr(|s| d.get_proc_address(s)) };
        let mut ui = ui::Ui::new(gfx::Gfx::new(gl), self.parts.take().ok_or("already open")?);
        ui.g.scale = w.scale_factor() as f32;
        let s = w.inner_size();
        ui.g.size = (s.width as i32, s.height as i32);
        self.ui = Some(ui);
        #[cfg(windows)]
        if let Ok(raw_window_handle::RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
            let m = media::Media::new(h.hwnd.get(), self.shared.clone(), self.tx.clone());
            self.media = m.inspect_err(|e| log::warn!("no media controls: {e}")).ok();
        }
        self.win = Some((w, surf, ctx));
        self.poke();
        Ok(())
    }

    fn key(&mut self, k: &Key, text: Option<&str>) {
        let Some(ui) = &mut self.ui else { return };
        let ctrl = self.mods.control_key() || self.mods.super_key();
        match k {
            Key::Named(n) => match n {
                NamedKey::Escape => ui.key(ui::Press::Escape),
                NamedKey::Enter => ui.key(ui::Press::Enter),
                NamedKey::Backspace => ui.key(ui::Press::Backspace),
                NamedKey::ArrowLeft => ui.key(ui::Press::Left),
                NamedKey::ArrowRight => ui.key(ui::Press::Right),
                NamedKey::ArrowUp => ui.key(ui::Press::Up),
                NamedKey::ArrowDown => ui.key(ui::Press::Down),
                NamedKey::F11 => ui.key(ui::Press::Fullscreen),
                NamedKey::Space => ui.key(ui::Press::Char(' ')),
                _ => {}
            },
            Key::Character(c) if ctrl => {
                if c.eq_ignore_ascii_case("v") {
                    ui.key(ui::Press::Paste)
                } else if c.eq_ignore_ascii_case("m") {
                    ui.key(ui::Press::Mini)
                } else if c.eq_ignore_ascii_case("k") || c.eq_ignore_ascii_case("f") {
                    ui.key(ui::Press::Search)
                }
            }
            _ => text.unwrap_or("").chars().filter(|c| !c.is_control()).for_each(|c| ui.key(ui::Press::Char(c))),
        }
    }
}

impl ApplicationHandler<()> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.win.is_none()
            && let Err(e) = self.open(el)
        {
            log::error!("Lowglow needs OpenGL 3.3: {e}");
            eprintln!("Lowglow needs OpenGL 3.3: {e}");
            el.exit();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, _: ()) {
        if self.shared.state.lock().unwrap().restart.is_some() {
            return el.exit();
        }
        #[cfg(windows)]
        if let Some(m) = &mut self.media {
            m.update(&self.shared);
        }
        self.poke();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: winit::event::StartCause) {
        if Instant::now() >= self.next
            && !self.hidden
            && let (Some((w, ..)), Some(ui)) = (&self.win, &self.ui)
            && (ui.moving() || self.awake > Instant::now())
        {
            w.request_redraw();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if !self.dropped.is_empty() && let Some(ui) = &mut self.ui {
            ui.drop_files(std::mem::take(&mut self.dropped));
        }
        let run = self.ui.as_ref().is_some_and(|u| u.moving()) || self.awake > Instant::now();
        el.set_control_flow(if run && !self.hidden {
            ControlFlow::WaitUntil(self.next.max(Instant::now() + Duration::from_millis(1)))
        } else {
            ControlFlow::Wait
        });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let (Some(ui), Some((w, surf, ctx))) = (&mut self.ui, &self.win) else { return };
        match e {
            WindowEvent::CloseRequested => return el.exit(),
            WindowEvent::Resized(s) => {
                self.hidden = s.width == 0 || s.height == 0;
                if let (Some(x), Some(y)) = (NonZeroU32::new(s.width), NonZeroU32::new(s.height)) {
                    surf.resize(ctx, x, y);
                    ui.g.size = (s.width as i32, s.height as i32);
                }
            }
            WindowEvent::Occluded(o) => self.hidden = o,
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => ui.g.scale = scale_factor as f32,
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position: p, .. } => {
                ui.mouse = (p.x as f32 / ui.g.scale, p.y as f32 / ui.g.scale);
                ui.touched = Instant::now();
            }
            WindowEvent::DroppedFile(p) => self.dropped.push(p),
            // Something being dragged stays where it is.
            WindowEvent::CursorLeft { .. } if ui.down => {}
            WindowEvent::CursorLeft { .. } => ui.mouse = (-1.0, -1.0),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                ui.down = state == ElementState::Pressed;
                if ui.down {
                    ui.presses.push_back(ui.mouse);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Right, .. } => ui.right = true,
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Back, .. } => ui.key(ui::Press::Return),
            WindowEvent::MouseWheel { delta, .. } => {
                ui.wheel += match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 56.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / ui.g.scale,
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event.logical_key, event.text.as_deref())
            }
            WindowEvent::RedrawRequested => {
                self.next = Instant::now() + Duration::from_millis(if ui.lively() { 14 } else { 32 });
                while !ui.frame() {}
                w.set_cursor(if ui.pointer { CursorIcon::Pointer } else { CursorIcon::Default });
                w.set_cursor_visible(!ui.idle_cursor());
                if ui.fullscreen != w.fullscreen().is_some() {
                    w.set_fullscreen(ui.fullscreen.then_some(Fullscreen::Borderless(None)));
                }
                if ui.mini != self.full.is_some() {
                    let s = w.scale_factor();
                    match self.full.take() {
                        None => {
                            self.full = Some(w.inner_size());
                            w.set_maximized(false);
                            w.set_min_inner_size(None::<LogicalSize<f64>>);
                            w.set_decorations(false);
                            w.set_window_level(WindowLevel::AlwaysOnTop);
                            let _ = w.request_inner_size(LogicalSize::new(ui::MINI.0 as f64, ui::MINI.1 as f64));
                        }
                        Some(old) => {
                            w.set_window_level(WindowLevel::Normal);
                            w.set_decorations(true);
                            let _ = w.request_inner_size(old.to_logical::<f64>(s));
                            w.set_min_inner_size(Some(LogicalSize::new(760.0, 520.0)));
                        }
                    }
                }
                if std::mem::take(&mut ui.grab) {
                    ui.down = false; // the system takes over the mouse
                    let _ = w.drag_window();
                }
                w.pre_present_notify();
                let _ = surf.swap_buffers(ctx);
                return;
            }
            _ => return,
        }
        self.poke();
    }
}

/// Windows picks the right size from the program file; elsewhere one picture has to do.
fn icon() -> Option<winit::window::Icon> {
    #[cfg(windows)]
    return winit::platform::windows::IconExtWindows::from_resource(1, None).ok();
    #[cfg(not(windows))]
    {
        let i = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
        winit::window::Icon::from_rgba(i.to_vec(), i.width(), i.height()).ok()
    }
}

/// glibc gives every thread its own heap; two are plenty here and save several megabytes.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_heaps() {
    unsafe extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
    }
    const M_ARENA_MAX: i32 = -8;
    unsafe { mallopt(M_ARENA_MAX, 2) };
}

fn main() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    trim_heaps();
    logfile::start();
    update::tidy();
    std::panic::set_hook(Box::new(|p| {
        log::error!("crash: {p}");
        eprintln!("{p}");
    }));
    let el = EventLoop::<()>::with_user_event().build().expect("event loop");
    let proxy = std::sync::Mutex::new(el.create_proxy());
    let wake = Box::new(move || {
        let _ = proxy.lock().unwrap().send_event(());
    });
    let link = engine::start(std::env::args().any(|a| a == "--demo"), wake);
    let now = Instant::now();
    let (shared, tx) = link.clone();
    let mut app = App { shared: shared.clone(), ui: None, parts: Some(link), win: None, mods: ModifiersState::empty(), hidden: false, awake: now, next: now, full: None, dropped: vec![], #[cfg(windows)] media: None, #[cfg(windows)] tx: tx.clone() };
    el.run_app(&mut app).expect("run");
    shared.close();
    let (done, wait) = std::sync::mpsc::channel();
    if tx.send(engine::Cmd::Quit(done)).is_ok() {
        let _ = wait.recv_timeout(Duration::from_millis(1500));
    }
    let next = shared.state.lock().unwrap().restart.take();
    if let Some(exe) = next
        && let Err(e) = std::process::Command::new(&exe).spawn()
    {
        log::error!("could not restart: {e}");
    }
}
