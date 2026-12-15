//! LRCLIB (`https://lrclib.net`) lyrics provider.

use reqwest::Client;
use serde::Deserialize;
use tracing::{debug, warn};

use crate::lrc::{parse_lrc, plain_from_lines};
use crate::types::{LyricsData, LyricsQuery};

const LRCLIB_GET_URL: &str = "https://lrclib.net/api/get";
const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibTrack {
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
}

/// Client for the public LRCLIB API (`/api/get` and `/api/search`).
#[derive(Debug, Clone)]
pub struct LrclibProvider {
    client: Client,
}

impl LrclibProvider {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    /// Fetch lyrics from LRCLIB, trying `/api/get` first when duration is known, then `/api/search`.
    pub async fn fetch(&self, query: &LyricsQuery, synced_only: bool) -> Option<LyricsData> {
        let (title, author) = clean_query(&query.title, &query.author);
        if title.is_empty() {
            return None;
        }

        // 1. Try exact match via `/api/get` if we have both artist and duration.
        if !author.is_empty() {
            if let Some(duration_ms) = query.duration_ms {
                let duration_secs = (duration_ms / 1000).to_string();
                if let Some(track) = self.fetch_get(&title, &author, &duration_secs).await {
                    if let Some(data) = convert_track(&track, &query.source_name, synced_only) {
                        return Some(data);
                    }
                }
            }
        }

        // 2. Fall back to `/api/search` with structured track_name + artist_name.
        let candidates = self.fetch_search(&title, &author).await;
        if let Some(best) = pick_best_candidate(&candidates, query.duration_ms, synced_only) {
            if let Some(data) = convert_track(best, &query.source_name, synced_only) {
                return Some(data);
            }
        }

        // 3. If cleaned title differs from raw or artist was noisy, try a broad `q` search.
        if !author.is_empty() {
            let q = format!("{author} {title}");
            let fallback = self.fetch_search_q(&q).await;
            if let Some(best) = pick_best_candidate(&fallback, query.duration_ms, synced_only) {
                if let Some(data) = convert_track(best, &query.source_name, synced_only) {
                    return Some(data);
                }
            }
        }

        None
    }

    async fn fetch_get(&self, title: &str, author: &str, duration_secs: &str) -> Option<LrclibTrack> {
        let resp = self
            .client
            .get(LRCLIB_GET_URL)
            .query(&[
                ("track_name", title),
                ("artist_name", author),
                ("duration", duration_secs),
            ])
            .send()
            .await
            .map_err(|err| {
                warn!(error = %err, "lrclib /api/get request failed");
                err
            })
            .ok()?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            debug!(title, author, "lrclib /api/get returned 404");
            return None;
        }
        if !resp.status().is_success() {
            warn!(status = %resp.status(), "lrclib /api/get returned non-success status");
            return None;
        }

        resp.json::<LrclibTrack>().await.ok()
    }

    async fn fetch_search(&self, title: &str, author: &str) -> Vec<LrclibTrack> {
        let mut req = self
            .client
            .get(LRCLIB_SEARCH_URL)
            .query(&[("track_name", title)]);
        if !author.is_empty() {
            req = req.query(&[("artist_name", author)]);
        }

        let Ok(resp) = req.send().await else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        resp.json::<Vec<LrclibTrack>>().await.unwrap_or_default()
    }

    async fn fetch_search_q(&self, q: &str) -> Vec<LrclibTrack> {
        let Ok(resp) = self
            .client
            .get(LRCLIB_SEARCH_URL)
            .query(&[("q", q)])
            .send()
            .await
        else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        resp.json::<Vec<LrclibTrack>>().await.unwrap_or_default()
    }
}

fn convert_track(track: &LrclibTrack, source_name: &str, synced_only: bool) -> Option<LyricsData> {
    if track.instrumental {
        return None;
    }

    let lines = track
        .synced_lyrics
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_lrc)
        .filter(|l| !l.is_empty());

    if synced_only && lines.is_none() {
        return None;
    }

    let text = track
        .plain_lyrics
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| lines.as_deref().map(plain_from_lines))
        .unwrap_or_default();

    if text.is_empty() && lines.is_none() {
        return None;
    }

    Some(LyricsData {
        source_name: source_name.to_owned(),
        provider: "lrclib".to_owned(),
        text,
        lines,
    })
}

fn pick_best_candidate<'a>(
    candidates: &'a [LrclibTrack],
    duration_ms: Option<u64>,
    synced_only: bool,
) -> Option<&'a LrclibTrack> {
    let target_secs = duration_ms.map(|ms| ms as f64 / 1000.0);

    candidates
        .iter()
        .filter(|c| !c.instrumental)
        .filter(|c| {
            let has_synced = c
                .synced_lyrics
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let has_plain = c
                .plain_lyrics
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            if synced_only {
                has_synced
            } else {
                has_synced || has_plain
            }
        })
        .min_by_key(|c| {
            let has_synced = c
                .synced_lyrics
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let sync_penalty: u64 = if has_synced { 0 } else { 10_000 };
            let dur_diff: u64 = match (target_secs, c.duration) {
                (Some(t), Some(d)) => ((t - d).abs() * 10.0) as u64,
                _ => 50,
            };
            sync_penalty + dur_diff
        })
}

/// Strip common YouTube/aggregator suffixes from title and author for cleaner matching.
fn clean_query(raw_title: &str, raw_author: &str) -> (String, String) {
    let mut author = raw_author.trim().to_owned();
    if let Some(stripped) = author.strip_suffix(" - Topic") {
        author = stripped.trim().to_owned();
    }
    if author.eq_ignore_ascii_case("unknown artist") || author.eq_ignore_ascii_case("various artists")
    {
        author.clear();
    }

    let mut title = raw_title.trim().to_owned();
    for suffix in [
        "(Official Video)",
        "(Official Music Video)",
        "(Official Audio)",
        "(Official Lyric Video)",
        "(Lyric Video)",
        "(Lyrics)",
        "[Official Video]",
        "[Official Music Video]",
        "[Official Audio]",
        "[Lyrics]",
    ] {
        if let Some(pos) = title.to_lowercase().find(&suffix.to_lowercase()) {
            title.replace_range(pos..pos + suffix.len(), "");
        }
    }
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");

    (title, author)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_query_strips_youtube_noise() {
        let (title, author) = clean_query("Never Gonna Give You Up (Official Video)", "Rick Astley - Topic");
        assert_eq!(title, "Never Gonna Give You Up");
        assert_eq!(author, "Rick Astley");
    }

    #[test]
    fn pick_best_prefers_synced_and_closest_duration() {
        let candidates = vec![
            LrclibTrack {
                duration: Some(200.0),
                instrumental: false,
                plain_lyrics: Some("plain only".to_owned()),
                synced_lyrics: None,
            },
            LrclibTrack {
                duration: Some(212.0),
                instrumental: false,
                plain_lyrics: Some("plain".to_owned()),
                synced_lyrics: Some("[00:01.00]synced".to_owned()),
            },
            LrclibTrack {
                duration: Some(250.0),
                instrumental: false,
                plain_lyrics: Some("plain".to_owned()),
                synced_lyrics: Some("[00:01.00]far".to_owned()),
            },
        ];

        let best = pick_best_candidate(&candidates, Some(213_000), false).unwrap();
        assert_eq!(best.duration, Some(212.0));
    }
}
