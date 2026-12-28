use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::Serialize;
use std::sync::Mutex;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, InputStreamOptions};

#[derive(Debug, Clone, Serialize)]
pub struct MediaState {
    pub active: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_name: String,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub thumbnail: Option<String>,
    pub session_count: usize,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            active: false,
            is_playing: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            app_name: String::new(),
            position_secs: 0.0,
            duration_secs: 0.0,
            thumbnail: None,
            session_count: 0,
        }
    }
}

struct ThumbnailCache {
    key: String,
    data_uri: Option<String>,
}

static THUMB_CACHE: Mutex<Option<ThumbnailCache>> = Mutex::new(None);

pub fn clear_thumbnail() {
    if let Ok(mut cache) = THUMB_CACHE.lock() {
        *cache = None;
    }
}

fn prettify_app_id(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("msedge") || lower.contains("microsoftedge") {
        return "Edge".into();
    }
    if lower.contains("chrome") {
        return "Chrome".into();
    }
    if lower.contains("firefox") {
        return "Firefox".into();
    }
    if lower.contains("brave") {
        return "Brave".into();
    }
    if lower.contains("spotify") {
        return "Spotify".into();
    }
    if lower.contains("vlc") {
        return "VLC".into();
    }
    if lower.contains("foobar") {
        return "foobar2000".into();
    }
    if lower.contains("applemusic") || lower.contains("itunes") {
        return "Apple Music".into();
    }
    if lower.contains("zunemusic") || lower.contains("mediaplayer") {
        return "Media Player".into();
    }
    if lower.contains("discord") {
        return "Discord".into();
    }
    if lower.contains("telegram") {
        return "Telegram".into();
    }
    if lower.contains("zalo") {
        return "Zalo".into();
    }
    if lower.contains("coccoc") {
        return "CocCoc".into();
    }
    let clean = raw
        .rsplit(['\\', '/', '!', '.'])
        .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("exe") && !s.eq_ignore_ascii_case("app"))
        .unwrap_or("Media");
    let mut chars = clean.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().to_string() + chars.as_str(),
        None => "Media".into(),
    }
}

fn read_thumbnail(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let content_type = stream
        .ContentType()
        .ok()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "image/png".to_string());

    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let _ = reader.SetInputStreamOptions(InputStreamOptions::ReadAhead);
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;

    // Downscale album art to <= 80x80 JPEG (~2-4 KB) instead of holding multi-MB PNG base64 in Rust + V8 heap
    if let Ok(img) = image::load_from_memory(&buf) {
        let thumb = img.thumbnail(80, 80).to_rgb8();
        let mut jpeg_out = Vec::with_capacity(4096);
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_out, 78);
        if enc
            .encode(
                thumb.as_raw(),
                thumb.width(),
                thumb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .is_ok()
            && !jpeg_out.is_empty()
        {
            return Some(format!("data:image/jpeg;base64,{}", B64.encode(&jpeg_out)));
        }
    }

    let b64 = B64.encode(&buf);
    Some(format!("data:{};base64,{}", content_type, b64))
}

pub fn get_media_state() -> MediaState {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return MediaState::default();
    };
    let Ok(manager) = op.get() else {
        return MediaState::default();
    };

    let sessions = manager.GetSessions().ok();
    let session_count = sessions.as_ref().and_then(|s| s.Size().ok()).unwrap_or(0) as usize;

    let session = match manager.GetCurrentSession() {
        Ok(s) => s,
        Err(_) => {
            // Try picking first playing session if current session is unavailable
            let Some(list) = sessions else {
                return MediaState::default();
            };
            let mut chosen = None;
            for i in 0..session_count as u32 {
                if let Ok(s) = list.GetAt(i) {
                    chosen = Some(s);
                    break;
                }
            }
            match chosen {
                Some(s) => s,
                None => return MediaState::default(),
            }
        }
    };

    let Ok(props_op) = session.TryGetMediaPropertiesAsync() else {
        return MediaState::default();
    };
    let Ok(props) = props_op.get() else {
        return MediaState::default();
    };

    let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    let album = props.AlbumTitle().map(|s| s.to_string()).unwrap_or_default();
    if title.trim().is_empty() && artist.trim().is_empty() {
        return MediaState::default();
    }

    let raw_app = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let app_name = prettify_app_id(&raw_app);

    let playback = session.GetPlaybackInfo().ok();
    let status = playback
        .as_ref()
        .and_then(|p| p.PlaybackStatus().ok())
        .unwrap_or(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed);
    let is_playing = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;

    let mut position_secs = 0.0;
    let mut duration_secs = 0.0;
    if let Ok(tl) = session.GetTimelineProperties() {
        let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
        let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
        let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
        let dur_ticks = (end - start).max(0);
        let mut pos_ticks = (pos - start).max(0);

        // Interpolate live playback position using LastUpdatedTime when playing
        if is_playing {
            if let Ok(last_updated) = tl.LastUpdatedTime() {
                if last_updated.UniversalTime > 0 {
                    // Windows FILETIME (100ns ticks since 1601-01-01)
                    let now_unix_100ns = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) / 100;
                    let now_ft = now_unix_100ns + 116_444_736_000_000_000i64;
                    let delta = (now_ft - last_updated.UniversalTime).max(0);
                    if delta < 3600 * 10_000_000 {
                        pos_ticks += delta;
                    }
                }
            }
        }

        if dur_ticks > 0 {
            pos_ticks = pos_ticks.min(dur_ticks);
        }
        position_secs = (pos_ticks as f64) / 10_000_000.0;
        duration_secs = (dur_ticks as f64) / 10_000_000.0;
    }

    let cache_key = format!("{}|{}|{}", raw_app, title, artist);
    let thumbnail = {
        let mut guard = THUMB_CACHE.lock().unwrap();
        if let Some(ref c) = *guard {
            if c.key == cache_key {
                c.data_uri.clone()
            } else {
                let fresh = read_thumbnail(&props);
                *guard = Some(ThumbnailCache {
                    key: cache_key,
                    data_uri: fresh.clone(),
                });
                fresh
            }
        } else {
            let fresh = read_thumbnail(&props);
            *guard = Some(ThumbnailCache {
                key: cache_key,
                data_uri: fresh.clone(),
            });
            fresh
        }
    };

    MediaState {
        active: true,
        is_playing,
        title,
        artist,
        album,
        app_name,
        position_secs,
        duration_secs,
        thumbnail,
        session_count,
    }
}

pub fn media_play_pause() -> bool {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TryTogglePlayPauseAsync()
        .ok()
        .and_then(|o| o.get().ok())
        .unwrap_or(false)
}

pub fn media_next() -> bool {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TrySkipNextAsync()
        .ok()
        .and_then(|o| o.get().ok())
        .unwrap_or(false)
}

pub fn media_prev() -> bool {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TrySkipPreviousAsync()
        .ok()
        .and_then(|o| o.get().ok())
        .unwrap_or(false)
}

pub fn media_seek(seconds: f64) -> bool {
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else { return false };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    let start_ticks = session
        .GetTimelineProperties()
        .ok()
        .and_then(|t| t.StartTime().ok())
        .map(|t| t.Duration)
        .unwrap_or(0);
    let target_ticks = start_ticks + (seconds.max(0.0) * 10_000_000.0) as i64;
    session
        .TryChangePlaybackPositionAsync(target_ticks)
        .ok()
        .and_then(|o| o.get().ok())
        .unwrap_or(false)
}
