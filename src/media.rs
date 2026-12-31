//! Windows' own media controls: the popup with the song, and the media keys on keyboards and headsets.
use crate::engine::{Cmd, Shared};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::*;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Ref, Result, factory};

pub struct Media {
    c: SystemMediaTransportControls,
    /// Song, its name and picture as last shown.
    told: Option<(String, String, String)>,
    playing: Option<bool>,
    /// Where the song was when Windows was last told, and when that was.
    at: (f32, std::time::Instant),
}

fn span(ms: f32) -> TimeSpan {
    TimeSpan { Duration: ms as i64 * 10_000 }
}

impl Media {
    pub fn new(window: isize, s: Arc<Shared>, tx: UnboundedSender<Cmd>) -> Result<Self> {
        let i = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let c: SystemMediaTransportControls = unsafe { i.GetForWindow(HWND(window as *mut _))? };
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsNextEnabled(true)?;
        c.SetIsPreviousEnabled(true)?;
        let to = tx.clone();
        c.ButtonPressed(&TypedEventHandler::new(move |_, e: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
            let playing = s.state.lock().unwrap().playing;
            let cmd = match e.ok()?.Button()? {
                SystemMediaTransportControlsButton::Play if !playing => Cmd::Toggle,
                SystemMediaTransportControlsButton::Pause if playing => Cmd::Toggle,
                SystemMediaTransportControlsButton::Next => Cmd::Next,
                SystemMediaTransportControlsButton::Previous => Cmd::Prev,
                _ => return Ok(()),
            };
            let _ = to.send(cmd);
            Ok(())
        }))?;
        // Dragging the bar in the popup; older versions of Windows have none.
        let _ = c.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, e: Ref<PlaybackPositionChangeRequestedEventArgs>| {
            let _ = tx.send(Cmd::Seek((e.ok()?.RequestedPlaybackPosition()?.Duration / 10_000).max(0) as u32));
            Ok(())
        }));
        Ok(Media { c, told: None, playing: None, at: (0.0, std::time::Instant::now()) })
    }

    /// Tell Windows what changed, if anything did.
    pub fn update(&mut self, s: &Shared) {
        if let Err(e) = self.show(s) {
            log::warn!("media controls: {e}");
        }
    }

    fn show(&mut self, s: &Shared) -> Result<()> {
        let (now, playing) = {
            let st = s.state.lock().unwrap();
            (st.now.clone(), st.playing)
        };
        let Some((uri, m)) = now.filter(|n| !n.1.name.is_empty()) else { return Ok(()) };
        let key = (uri, m.name.clone(), m.cover.clone());
        let fresh = self.told.as_ref() != Some(&key);
        if fresh {
            let first = self.told.replace(key).is_none();
            if first {
                self.c.SetIsEnabled(true)?;
            }
            let d = self.c.DisplayUpdater()?;
            d.ClearAll()?;
            d.SetType(MediaPlaybackType::Music)?;
            let p = d.MusicProperties()?;
            p.SetTitle(&HSTRING::from(&m.name))?;
            p.SetArtist(&HSTRING::from(&m.artist))?;
            if !m.cover.is_empty() {
                let url = HSTRING::from(format!("https://i.scdn.co/image/{}", m.cover));
                d.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&url)?)?)?;
            }
            d.Update()?;
        }
        let turned = self.playing != Some(playing);
        if turned {
            self.playing = Some(playing);
            self.c.SetPlaybackStatus(if playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        }
        let pos = s.mixer.position().map_or(0.0, |p| p.1 as f32);
        let due = self.at.0 + if playing { self.at.1.elapsed().as_millis() as f32 } else { 0.0 };
        if fresh || turned || (pos - due).abs() > 1500.0 {
            self.at = (pos, std::time::Instant::now());
            let t = SystemMediaTransportControlsTimelineProperties::new()?;
            t.SetStartTime(span(0.0))?;
            t.SetMinSeekTime(span(0.0))?;
            t.SetEndTime(span(m.ms as f32))?;
            t.SetMaxSeekTime(span(m.ms as f32))?;
            t.SetPosition(span(pos.min(m.ms as f32)))?;
            self.c.UpdateTimelineProperties(&t)?;
        }
        Ok(())
    }
}
