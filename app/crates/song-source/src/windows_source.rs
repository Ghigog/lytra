//! Windows. Reads the system media controls (the flyout next to the volume
//! slider) in process.

use std::time::Duration;

use windows::core::Result;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use crate::track::{choose_session, Sample, Tracker};
use crate::{epoch_ms, SourceEvent, Stop};

const POLL: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(5);
/// This many failed polls in a row and detection is reported as broken.
const FAILURES_BEFORE_REPORT: u32 = 4;
/// 100 ns ticks from 1601, where Windows time starts, to 1970.
const EPOCH_DIFFERENCE_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_MS: i64 = 10_000;

const UNAVAILABLE: &str = "Lytra can't read Windows media controls. Try restarting Lytra; \
                           it needs Windows 10 version 1809 or newer.";

/// Keeps the Windows Runtime initialised on this thread.
struct Runtime;

impl Runtime {
    fn start() -> Result<Self> {
        // SAFETY: balanced by `RoUninitialize` in `drop`, on the same thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: only exists after a successful `RoInitialize` on this thread.
        unsafe { RoUninitialize() };
    }
}

pub(crate) fn run(stop: &Stop, output: &mut dyn FnMut(SourceEvent)) {
    let unavailable = || SourceEvent::Unavailable {
        message: UNAVAILABLE.into(),
    };
    // Declared first so that it outlives every Windows object below.
    let _runtime = match Runtime::start() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("lytra: could not start the Windows Runtime: {error}");
            output(unavailable());
            while !stop.wait(RETRY) {}
            return;
        }
    };

    let mut manager: Option<SessionManager> = None;
    let mut previous: Option<String> = None;
    let mut tracker = Tracker::default();
    let mut failures = 0u32;

    while !stop.is_set() {
        let result = match &manager {
            Some(manager) => read(manager, &mut previous),
            None => SessionManager::RequestAsync()
                .and_then(|request| request.join())
                .and_then(|new| read(manager.insert(new), &mut previous)),
        };
        let wait = match result {
            Ok(sample) => {
                failures = 0;
                match sample {
                    Some(sample) => {
                        output(SourceEvent::NowPlaying(tracker.update(sample, epoch_ms())))
                    }
                    None => {
                        tracker.clear();
                        output(SourceEvent::Idle);
                    }
                }
                POLL
            }
            Err(error) => {
                failures = failures.saturating_add(1);
                manager = None;
                if failures >= FAILURES_BEFORE_REPORT {
                    if failures == FAILURES_BEFORE_REPORT {
                        eprintln!("lytra: reading media controls failed: {error}");
                    }
                    output(unavailable());
                    RETRY
                } else {
                    POLL
                }
            }
        };
        stop.wait(wait);
    }
}

fn is_playing(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .is_ok_and(|status| status == PlaybackStatus::Playing)
}

/// The song of the session worth following. `previous` remembers which app
/// that was, so two playing apps do not take turns.
fn read(manager: &SessionManager, previous: &mut Option<String>) -> Result<Option<Sample>> {
    let sessions: Vec<Session> = manager.GetSessions()?.into_iter().collect();
    let ids: Vec<String> = sessions.iter().map(app_id).collect();
    let playing: Vec<bool> = sessions.iter().map(is_playing).collect();
    // There may be no current session, which arrives as an error.
    let current = manager
        .GetCurrentSession()
        .ok()
        .map(|session| app_id(&session))
        .and_then(|id| ids.iter().position(|other| *other == id));
    let last = previous
        .as_ref()
        .and_then(|id| ids.iter().position(|other| other == id));
    let Some(index) = choose_session(&playing, current, last) else {
        return Ok(None);
    };
    *previous = Some(ids[index].clone());
    // A session can close while being read. That is not a broken system.
    Ok(sample(&sessions[index], playing[index]).ok().flatten())
}

fn app_id(session: &Session) -> String {
    session
        .SourceAppUserModelId()
        .map(|id| id.to_string())
        .unwrap_or_default()
}

fn sample(session: &Session, playing: bool) -> Result<Option<Sample>> {
    let media = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = media.Title()?.to_string();
    if title.is_empty() {
        return Ok(None);
    }
    let mut artist = media.Artist()?.to_string();
    if artist.is_empty() {
        artist = media.AlbumArtist()?.to_string();
    }

    let timeline = session.GetTimelineProperties()?;
    let start = timeline.StartTime()?.Duration;
    let end = timeline.EndTime()?.Duration;
    let position = timeline.Position()?.Duration;
    let updated = timeline.LastUpdatedTime()?.UniversalTime;
    let to_ms = |ticks: i64| u64::try_from(ticks / TICKS_PER_MS).unwrap_or(0);
    // Players that publish no timeline leave everything at zero.
    let updated_at_ms = (updated > EPOCH_DIFFERENCE_TICKS)
        .then(|| (updated - EPOCH_DIFFERENCE_TICKS) / TICKS_PER_MS);

    Ok(Some(Sample {
        title,
        artist,
        album: media.AlbumTitle()?.to_string(),
        duration_ms: to_ms(end.saturating_sub(start)),
        playing,
        position_ms: updated_at_ms.map(|_| to_ms(position.saturating_sub(start))),
        updated_at_ms,
        // Absent for most players.
        rate: session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackRate())
            .and_then(|rate| rate.Value())
            .unwrap_or(1.0),
    }))
}
