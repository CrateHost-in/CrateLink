//! Audio source manager trait and Lavalink v4 binary track encoding/decoding.

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;

use crate::error::{FriendlyException, Result};
use crate::search::{AudioSearchResult, SearchType};
use crate::track::{AudioTrack, AudioTrackInfo, LoadResult};

const TRACK_INFO_VERSIONED: u32 = 1 << 30;
const TRACK_INFO_VERSION: u8 = 3;

/// Metadata decoded from a base64-encoded track when no matching source manager is registered.
#[derive(Debug, Clone)]
pub struct DecodedTrackInfo {
    /// Decoded track metadata.
    pub info: AudioTrackInfo,
    /// Source manager name stored in the payload.
    pub source_name: String,
    /// Trailing source-specific bytes.
    pub detail: Vec<u8>,
}

/// A pluggable audio source (YouTube, HTTP, SoundCloud, local files, etc.).
#[async_trait]
pub trait AudioSourceManager: Send + Sync {
    /// Unique source name (e.g., `"youtube"`, `"http"`, `"local"`).
    fn source_name(&self) -> &str;

    /// Resolve `identifier` into a [`LoadResult`].
    async fn load_item(&self, identifier: &str) -> LoadResult;

    /// Categorized search (`GET /v4/loadsearch`). Returns `None` if unsupported.
    async fn load_search(
        &self,
        _query: &str,
        _types: &[SearchType],
    ) -> Option<AudioSearchResult> {
        None
    }

    /// Encode source-specific track bytes after the standard header.
    fn encode_track(&self, track: &dyn AudioTrack, out: &mut Vec<u8>) -> Result<()> {
        track.encode(out)
    }

    /// Decode a track from its standard [`AudioTrackInfo`] and source-specific `data`.
    fn decode_track(
        &self,
        _info: AudioTrackInfo,
        _data: &[u8],
    ) -> Result<Option<Box<dyn AudioTrack>>> {
        Ok(None)
    }
}

/// Encode a track in Lavalink v4's binary track format (version 3) and base64-encode it.
pub fn encode_track_base64(
    track: &dyn AudioTrack,
    source: Option<&dyn AudioSourceManager>,
) -> Result<String> {
    let mut payload = Vec::with_capacity(256);
    payload.push(TRACK_INFO_VERSION);

    let info = track.info();
    write_utf8(&mut payload, &info.title);
    write_utf8(&mut payload, &info.author);
    payload.extend_from_slice(&info.length.to_be_bytes());
    write_utf8(&mut payload, &info.identifier);
    payload.push(u8::from(info.is_stream));
    write_nullable_utf8(&mut payload, info.uri.as_deref());
    write_nullable_utf8(&mut payload, info.artwork_url.as_deref());
    write_nullable_utf8(&mut payload, info.isrc.as_deref());
    write_utf8(&mut payload, track.source_name());

    if let Some(src) = source {
        src.encode_track(track, &mut payload)?;
    } else {
        track.encode(&mut payload)?;
    }
    // Position field at the end (8 bytes, 0 on freshly encoded tracks).
    payload.extend_from_slice(&0i64.to_be_bytes());

    let header = (payload.len() as u32) | TRACK_INFO_VERSIONED;
    let mut framed = Vec::with_capacity(4 + payload.len());
    framed.extend_from_slice(&header.to_be_bytes());
    framed.extend_from_slice(&payload);

    Ok(BASE64.encode(&framed))
}

/// Decode a base64-encoded Lavalink track into [`DecodedTrackInfo`].
pub fn decode_track_base64(encoded: &str) -> Result<DecodedTrackInfo> {
    let raw = BASE64
        .decode(encoded.trim())
        .map_err(|e| FriendlyException::common("Invalid base64 track").with_cause(e.to_string()))?;

    if raw.len() < 4 {
        return Err(FriendlyException::common("Encoded track is too short"));
    }
    let header = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let flags = header >> 30;
    let payload_len = (header & 0x3FFF_FFFF) as usize;
    if raw.len() < 4 + payload_len {
        return Err(FriendlyException::common("Encoded track payload truncated"));
    }
    let payload = &raw[4..4 + payload_len];
    let mut cursor = 0usize;

    let version = if flags & 1 != 0 {
        read_u8(payload, &mut cursor)?
    } else {
        1
    };

    let title = read_utf8(payload, &mut cursor)?;
    let author = read_utf8(payload, &mut cursor)?;
    let length = read_u64(payload, &mut cursor)?;
    let identifier = read_utf8(payload, &mut cursor)?;
    let is_stream = read_u8(payload, &mut cursor)? != 0;
    let uri = read_nullable_utf8(payload, &mut cursor)?;
    let artwork_url = if version >= 3 {
        read_nullable_utf8(payload, &mut cursor)?
    } else {
        None
    };
    let isrc = if version >= 3 {
        read_nullable_utf8(payload, &mut cursor)?
    } else {
        None
    };
    let source_name = read_utf8(payload, &mut cursor)?;

    // Strip the trailing 8-byte position if present.
    let detail_end = payload.len().saturating_sub(8).max(cursor);
    let detail = payload[cursor..detail_end].to_vec();

    let info = AudioTrackInfo {
        identifier,
        title,
        author,
        length,
        is_stream,
        uri,
        artwork_url,
        isrc,
    };

    Ok(DecodedTrackInfo {
        info,
        source_name,
        detail,
    })
}

fn write_utf8(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(u16::MAX as usize) as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&bytes[..len as usize]);
}

fn write_nullable_utf8(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(val) => {
            out.push(1);
            write_utf8(out, val);
        }
        None => out.push(0),
    }
}

fn read_u8(buf: &[u8], cursor: &mut usize) -> Result<u8> {
    let b = *buf
        .get(*cursor)
        .ok_or_else(|| FriendlyException::common("Unexpected end of track payload"))?;
    *cursor += 1;
    Ok(b)
}

fn read_u16(buf: &[u8], cursor: &mut usize) -> Result<u16> {
    if *cursor + 2 > buf.len() {
        return Err(FriendlyException::common("Unexpected end of track payload"));
    }
    let val = u16::from_be_bytes([buf[*cursor], buf[*cursor + 1]]);
    *cursor += 2;
    Ok(val)
}

fn read_u64(buf: &[u8], cursor: &mut usize) -> Result<u64> {
    if *cursor + 8 > buf.len() {
        return Err(FriendlyException::common("Unexpected end of track payload"));
    }
    let val = u64::from_be_bytes(buf[*cursor..*cursor + 8].try_into().unwrap());
    *cursor += 8;
    Ok(val)
}

fn read_utf8(buf: &[u8], cursor: &mut usize) -> Result<String> {
    let len = read_u16(buf, cursor)? as usize;
    if *cursor + len > buf.len() {
        return Err(FriendlyException::common("Truncated UTF-8 string in track payload"));
    }
    let s = std::str::from_utf8(&buf[*cursor..*cursor + len])
        .map_err(|e| FriendlyException::common("Invalid UTF-8 in track payload").with_cause(e.to_string()))?
        .to_string();
    *cursor += len;
    Ok(s)
}

fn read_nullable_utf8(buf: &[u8], cursor: &mut usize) -> Result<Option<String>> {
    let present = read_u8(buf, cursor)?;
    if present != 0 {
        Ok(Some(read_utf8(buf, cursor)?))
    } else {
        Ok(None)
    }
}
