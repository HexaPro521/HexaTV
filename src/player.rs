//! Shows a channel with what the system has: Windows' own player, the browser's or Android's behind the window, or
//! another program (mpv or VLC) on Linux and the Mac.

use eframe::egui::{self, Rect, TextureHandle, Vec2};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Loading,
    Playing,
    Failed(String),
}
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The window draws the picture.
    Texture,
    /// The picture is behind the window, which leaves a hole for it.
    Behind,
    /// It has a window of its own.
    Outside,
}

pub trait Player {
    fn kind(&self) -> Kind;
    fn play(&mut self, url: &str, agent: &str);
    fn stop(&mut self);
    fn volume(&mut self, v: f32);
    fn state(&mut self) -> State;
    /// Where the picture is, in points. An empty place hides it.
    fn place(&mut self, _: Rect, _points: f32) {}
    fn picture(&mut self, _: &egui::Context) -> Option<(TextureHandle, Vec2)> {
        None
    }
}

#[cfg(windows)]
pub fn new(ctx: &egui::Context) -> Box<dyn Player> {
    match win::Win::new(ctx.clone()) {
        Ok(w) => Box::new(w),
        Err(_) => Box::new(Outside::default()),
    }
}
#[cfg(not(any(windows, target_arch = "wasm32")))]
pub fn new(_: &egui::Context) -> Box<dyn Player> {
    Box::new(Outside::default())
}

#[cfg(target_arch = "wasm32")]
pub struct Web;
#[cfg(target_arch = "wasm32")]
pub fn new(_: &egui::Context) -> Box<dyn Player> {
    Box::new(Web)
}
#[cfg(target_arch = "wasm32")]
impl Player for Web {
    fn kind(&self) -> Kind {
        Kind::Behind
    }
    fn play(&mut self, url: &str, agent: &str) {
        crate::web::tv_play(url, agent);
    }
    fn stop(&mut self) {
        crate::web::tv_stop();
    }
    fn volume(&mut self, v: f32) {
        crate::web::tv_volume(v);
    }
    fn state(&mut self) -> State {
        match crate::web::tv_state().as_str() {
            "" => State::Idle,
            "loading" => State::Loading,
            "playing" => State::Playing,
            e => State::Failed(e.to_string()),
        }
    }
    fn place(&mut self, r: Rect, points: f32) {
        crate::web::tv_place(r.left() * points, r.top() * points, r.width().max(0.0) * points, r.height().max(0.0) * points);
    }
}

/// Starts a player that is installed.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub struct Outside {
    child: Option<std::process::Child>,
    state: Option<State>,
}
#[cfg(not(target_arch = "wasm32"))]
impl Outside {
    /// The first of these programs that starts. Addresses always begin with http, so none is taken for an option.
    fn start(url: &str, agent: &str) -> Option<std::process::Child> {
        let mut mpv = vec!["--force-window=immediate".to_string(), "--title=HexaTV".into(), "--really-quiet".into()];
        let mut vlc = vec!["--quiet".to_string(), "--no-qt-privacy-ask".into()];
        if !agent.is_empty() {
            mpv.push(format!("--user-agent={agent}"));
            vlc.push(format!("--http-user-agent={agent}"));
        }
        let mut all = vec![("mpv".to_string(), mpv), ("vlc".into(), vlc.clone())];
        for v in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let (true, Ok(d)) = (cfg!(windows), std::env::var(v)) {
                all.push((format!("{d}\\VideoLAN\\VLC\\vlc.exe"), vlc.clone()));
            }
        }
        if cfg!(target_os = "macos") {
            all.push(("/Applications/VLC.app/Contents/MacOS/VLC".into(), vlc));
        }
        use std::process::{Command, Stdio};
        all.into_iter().find_map(|(exe, args)| Command::new(exe).args(args).arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok())
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Player for Outside {
    fn kind(&self) -> Kind {
        Kind::Outside
    }
    fn play(&mut self, url: &str, agent: &str) {
        self.stop();
        self.child = Outside::start(url, agent);
        self.state = Some(if self.child.is_some() { State::Playing } else { State::Failed("Install mpv or VLC, then HexaTV can show channels with it.".into()) });
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.state = None;
    }
    fn volume(&mut self, _: f32) {}
    fn state(&mut self) -> State {
        // Its window was closed.
        if self.child.as_mut().is_some_and(|c| c.try_wait().is_ok_and(|e| e.is_some())) {
            self.stop();
        }
        self.state.clone().unwrap_or(State::Idle)
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl Drop for Outside {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use eframe::egui::{Color32, ColorImage, TextureOptions};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};
    use windows::{
        Foundation::{TypedEventHandler, Uri},
        Graphics::DirectX::Direct3D11::IDirect3DSurface,
        Media::{Core::MediaSource, Playback::*},
        Win32::{
            Foundation::HMODULE,
            Graphics::{Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP}, Direct3D11::*, Dxgi::{Common::*, IDXGISurface}},
            System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface,
        },
        core::{HSTRING, Interface, Ref, Result as WinResult},
    };

    struct Shared {
        frame: Option<ColorImage>,
        state: State,
        /// Counts the channels: news about an earlier one is dropped.
        turn: u32,
    }
    pub struct Win {
        ctx: egui::Context,
        now: Option<MediaPlayer>,
        shared: Arc<Mutex<Shared>>,
        /// How wide the picture is on the screen, in pixels.
        wide: Arc<AtomicU32>,
        volume: f32,
        turn: u32,
        texture: Option<TextureHandle>,
    }

    /// Copies pictures out of the graphics card.
    struct Grabber {
        dev: ID3D11Device,
        dc: ID3D11DeviceContext,
        size: (u32, u32),
        tex: Option<(ID3D11Texture2D, ID3D11Texture2D, IDirect3DSurface)>,
    }
    // SAFETY: the device may be used from any thread, and the context, which may not be used by
    // two threads at once, only ever sits behind a mutex.
    unsafe impl Send for Grabber {}
    impl Grabber {
        fn new() -> WinResult<Self> {
            let make = |kind| {
                let (mut dev, mut dc) = (None, None);
                // SAFETY: the pointers are to variables that live longer than the call.
                unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut dc)) }
                    .or_else(|_| unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut dc)) })?;
                Ok::<_, windows::core::Error>((dev.unwrap(), dc.unwrap()))
            };
            let (dev, dc) = make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))?;
            Ok(Self { dev, dc, size: (0, 0), tex: None })
        }
        fn grab(&mut self, p: &MediaPlayer, wide: u32) -> WinResult<ColorImage> {
            let s = p.PlaybackSession()?;
            let (vw, vh) = (s.NaturalVideoWidth()?.max(1), s.NaturalVideoHeight()?.max(1));
            // More than the screen shows costs a lot to copy. In steps, or resizing the window would never rest.
            let k = (wide.clamp(320, 1920).next_multiple_of(160) as f64 / vw as f64).min(1.0);
            let size = (((vw as f64 * k) as u32).max(1), ((vh as f64 * k) as u32).max(1));
            // SAFETY: the mapped memory has `RowPitch` bytes for each of the `h` rows, until Unmap.
            unsafe {
                if self.size != size || self.tex.is_none() {
                    let mut d = D3D11_TEXTURE2D_DESC { Width: size.0, Height: size.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() };
                    let (mut gpu, mut cpu) = (None, None);
                    self.dev.CreateTexture2D(&d, None, Some(&mut gpu))?;
                    d.Usage = D3D11_USAGE_STAGING;
                    d.BindFlags = 0;
                    d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                    self.dev.CreateTexture2D(&d, None, Some(&mut cpu))?;
                    let (gpu, cpu) = (gpu.unwrap(), cpu.unwrap());
                    let surf: IDirect3DSurface = CreateDirect3D11SurfaceFromDXGISurface(&gpu.cast::<IDXGISurface>()?)?.cast()?;
                    self.tex = Some((gpu, cpu, surf));
                    self.size = size;
                }
                let (gpu, cpu, surf) = self.tex.as_ref().unwrap();
                p.CopyFrameToVideoSurface(surf)?;
                self.dc.CopyResource(cpu, gpu);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                self.dc.Map(cpu, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let (w, h) = (size.0 as usize, size.1 as usize);
                let mut px = Vec::with_capacity(w * h);
                for y in 0..h {
                    let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w * 4);
                    px.extend(row.chunks_exact(4).map(|c| Color32::from_rgb(c[2], c[1], c[0])));
                }
                self.dc.Unmap(cpu, 0);
                Ok(ColorImage::new([w, h], px))
            }
        }
    }

    impl Win {
        pub fn new(ctx: egui::Context) -> WinResult<Win> {
            // Windows without its media parts (the N editions) fails here.
            MediaPlayer::new()?.Close()?;
            Ok(Win { ctx, now: None, shared: Arc::new(Mutex::new(Shared { frame: None, state: State::Idle, turn: 0 })), wide: Arc::new(AtomicU32::new(1280)), volume: 1.0, turn: 0, texture: None })
        }
        fn open(&mut self, url: &str) -> WinResult<()> {
            let (turn, ctx) = (self.turn, self.ctx.clone());
            let shared = self.shared.clone();
            let set = move |s: State| {
                let mut g = shared.lock().unwrap();
                if g.turn == turn {
                    g.state = s;
                    ctx.request_repaint();
                }
            };
            let player = MediaPlayer::new()?;
            player.CommandManager()?.SetIsEnabled(false)?;
            player.SetVolume(self.volume as f64)?;
            player.SetRealTimePlayback(true)?;
            player.SetIsVideoFrameServerEnabled(true)?;
            let (s, ctx, wide, grab) = (self.shared.clone(), self.ctx.clone(), self.wide.clone(), Mutex::new(Grabber::new()?));
            player.VideoFrameAvailable(&TypedEventHandler::new(move |p: Ref<MediaPlayer>, _| {
                let w = wide.load(Relaxed);
                // Nobody sees it: only the sound goes on.
                if w > 0 && let (Some(p), Ok(mut g)) = (p.as_ref(), grab.lock()) && let Ok(img) = g.grab(p, w) {
                    let mut s = s.lock().unwrap();
                    if s.turn == turn {
                        s.frame = Some(img);
                        ctx.request_repaint();
                    }
                }
                Ok(())
            }))?;
            let f = set.clone();
            player.MediaOpened(&TypedEventHandler::new(move |_, _| {
                f(State::Playing);
                Ok(())
            }))?;
            let f = set.clone();
            player.MediaEnded(&TypedEventHandler::new(move |_, _| {
                f(State::Failed("The channel ended.".into()));
                Ok(())
            }))?;
            player.MediaFailed(&TypedEventHandler::new(move |_, a: Ref<MediaPlayerFailedEventArgs>| {
                let why = a.as_ref().and_then(|a| a.Error().ok()).map_or("It stopped.", |e| match e {
                    MediaPlayerError::SourceNotSupported => "It is off the air, or Windows does not know its format.",
                    MediaPlayerError::DecodingError => "Its picture is damaged.",
                    MediaPlayerError::NetworkError => "Its server does not answer.",
                    _ => "It stopped.",
                });
                set(State::Failed(why.into()));
                Ok(())
            }))?;
            player.SetSource(&MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(url))?)?)?;
            player.Play()?;
            self.now = Some(player);
            Ok(())
        }
    }
    impl Player for Win {
        fn kind(&self) -> Kind {
            Kind::Texture
        }
        fn play(&mut self, url: &str, _: &str) {
            self.stop();
            self.shared.lock().unwrap().state = State::Loading;
            if self.open(url).is_err() {
                self.shared.lock().unwrap().state = State::Failed("Windows cannot open this address.".into());
            }
        }
        fn stop(&mut self) {
            self.turn += 1;
            *self.shared.lock().unwrap() = Shared { frame: None, state: State::Idle, turn: self.turn };
            self.texture = None;
            if let Some(p) = self.now.take() {
                // Closing waits for the network.
                std::thread::spawn(move || p.Close());
            }
        }
        fn volume(&mut self, v: f32) {
            self.volume = v;
            if let Some(p) = &self.now {
                let _ = p.SetVolume(v as f64);
            }
        }
        fn state(&mut self) -> State {
            self.shared.lock().unwrap().state.clone()
        }
        fn place(&mut self, r: Rect, points: f32) {
            self.wide.store((r.width().max(0.0) * points) as u32, Relaxed);
        }
        fn picture(&mut self, ctx: &egui::Context) -> Option<(TextureHandle, Vec2)> {
            let new = self.shared.lock().unwrap().frame.take();
            if let Some(f) = new {
                match &mut self.texture {
                    Some(t) => t.set(f, TextureOptions::LINEAR),
                    None => self.texture = Some(ctx.load_texture("channel", f, TextureOptions::LINEAR)),
                }
            }
            self.texture.as_ref().map(|t| (t.clone(), t.resolution_vec2()))
        }
    }
    impl Drop for Win {
        fn drop(&mut self) {
            self.stop();
        }
    }
}
