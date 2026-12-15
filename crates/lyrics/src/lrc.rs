//! LRC (synced lyrics) parser supporting standard, multi-timestamp, offset, and enhanced word tags.

use crate::types::{LyricsLine, LyricsWord};

/// Parse a timestamp body like `01:23.45`, `01:23.456`, `01:23:45`, or `01:23` into milliseconds.
fn parse_timestamp_ms(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    let (mins_str, rest) = raw.split_once(':')?;
    let mins: u64 = mins_str.parse().ok()?;

    let (secs_str, frac_ms) = if let Some((s, f)) = rest.split_once('.') {
        (s, parse_fraction_ms(f)?)
    } else if let Some((s, f)) = rest.split_once(':') {
        (s, parse_fraction_ms(f)?)
    } else {
        (rest, 0)
    };

    let secs: u64 = secs_str.parse().ok()?;
    Some(mins * 60_000 + secs * 1_000 + frac_ms)
}

fn parse_fraction_ms(frac: &str) -> Option<u64> {
    if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val: u64 = match frac.len() {
        1 => frac.parse::<u64>().ok()? * 100,
        2 => frac.parse::<u64>().ok()? * 10,
        3 => frac.parse::<u64>().ok()?,
        _ => frac[..3].parse::<u64>().ok()?,
    };
    Some(val)
}

/// Apply a signed millisecond offset to a timestamp, saturating at zero.
fn apply_offset(ts: u64, offset_ms: i64) -> u64 {
    if offset_ms >= 0 {
        ts.saturating_add(offset_ms as u64)
    } else {
        ts.saturating_sub(offset_ms.unsigned_abs())
    }
}

/// Parse enhanced LRC word tags (`<mm:ss.xx>word`) if present in the line body.
/// Returns `(plain_text, Option<Vec<LyricsWord>>)`.
fn parse_enhanced_words(body: &str, offset_ms: i64) -> (String, Option<Vec<LyricsWord>>) {
    if !body.contains('<') {
        return (body.to_owned(), None);
    }

    let mut words: Vec<LyricsWord> = Vec::new();
    let mut plain = String::with_capacity(body.len());
    let mut cursor = 0;

    while let Some(rel_start) = body[cursor..].find('<') {
        let start = cursor + rel_start;
        if let Some(rel_end) = body[start + 1..].find('>') {
            let end = start + 1 + rel_end;
            let tag = &body[start + 1..end];
            if let Some(raw_ts) = parse_timestamp_ms(tag) {
                let ts = apply_offset(raw_ts, offset_ms);
                // Any text before the first tag is appended as-is to plain text.
                if start > cursor && words.is_empty() {
                    plain.push_str(&body[cursor..start]);
                }
                // Find the text belonging to this word (up to the next `<mm:ss...>` or end).
                let after = &body[end + 1..];
                let next_tag_rel = find_next_word_tag(after);
                let word_raw = match next_tag_rel {
                    Some(idx) => &after[..idx],
                    None => after,
                };
                let trimmed = word_raw.trim();
                if !trimmed.is_empty() {
                    if !plain.is_empty() && !plain.ends_with(' ') {
                        plain.push(' ');
                    }
                    plain.push_str(trimmed);
                    words.push(LyricsWord {
                        timestamp: ts,
                        duration: 0,
                        text: trimmed.to_owned(),
                    });
                }
                cursor = match next_tag_rel {
                    Some(idx) => end + 1 + idx,
                    None => body.len(),
                };
                continue;
            }
        }
        // Not a valid timestamp tag; copy literal `<` and advance.
        plain.push_str(&body[cursor..=start]);
        cursor = start + 1;
    }

    if cursor < body.len() {
        plain.push_str(&body[cursor..]);
    }

    if words.is_empty() {
        return (body.to_owned(), None);
    }

    // Compute per-word durations from consecutive word timestamps.
    for i in 0..words.len().saturating_sub(1) {
        words[i].duration = words[i + 1].timestamp.saturating_sub(words[i].timestamp);
    }

    (plain.trim().to_owned(), Some(words))
}

fn find_next_word_tag(s: &str) -> Option<usize> {
    let mut search_from = 0;
    while let Some(rel) = s[search_from..].find('<') {
        let pos = search_from + rel;
        if let Some(end_rel) = s[pos + 1..].find('>') {
            let tag = &s[pos + 1..pos + 1 + end_rel];
            if parse_timestamp_ms(tag).is_some() {
                return Some(pos);
            }
        }
        search_from = pos + 1;
    }
    None
}

/// Parse an LRC string into sorted [`LyricsLine`] entries with inferred line durations.
pub fn parse_lrc(input: &str) -> Vec<LyricsLine> {
    let mut offset_ms: i64 = 0;
    let mut raw_entries: Vec<(u64, String, Option<Vec<LyricsWord>>)> = Vec::new();

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        // Check for `[offset:123]` metadata tag.
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some((key, val)) = inner.split_once(':') {
                if key.trim().eq_ignore_ascii_case("offset") {
                    if let Ok(parsed) = val.trim().parse::<i64>() {
                        offset_ms = parsed;
                    }
                    continue;
                }
            }
        }

        let mut rest = line;
        let mut timestamps: Vec<u64> = Vec::new();

        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..close];
            if let Some(ts) = parse_timestamp_ms(tag) {
                timestamps.push(ts);
                rest = &rest[close + 1..];
            } else {
                // Metadata tag like `[ar:Artist]` or `[ti:Title]` — skip whole line if no timestamps yet.
                if timestamps.is_empty() {
                    rest = "";
                }
                break;
            }
        }

        if timestamps.is_empty() {
            continue;
        }

        let body = rest.trim();
        let (text, words) = parse_enhanced_words(body, offset_ms);

        for ts in timestamps {
            let adjusted = apply_offset(ts, offset_ms);
            raw_entries.push((adjusted, text.clone(), words.clone()));
        }
    }

    raw_entries.sort_by_key(|(ts, _, _)| *ts);

    let len = raw_entries.len();
    let mut lines = Vec::with_capacity(len);
    for (i, (ts, text, words)) in raw_entries.into_iter().enumerate() {
        let duration = if i + 1 < len {
            // We'll fill duration after pushing or peek below; compute via index?
            // Simpler: fill in a second pass.
            0
        } else {
            0
        };
        let mut entry = LyricsLine::line(ts, duration, text);
        entry.words = words;
        lines.push(entry);
    }

    for i in 0..lines.len().saturating_sub(1) {
        lines[i].duration = lines[i + 1].timestamp.saturating_sub(lines[i].timestamp);
    }

    lines
}

/// Join timed lines into plain text lyrics, skipping empty gap markers.
pub fn plain_from_lines(lines: &[LyricsLine]) -> String {
    lines
        .iter()
        .map(|l| l.text.as_str())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_multi_timestamp_lrc() {
        let input = "\
[ti:Test Song]
[ar:Test Artist]
[00:05.50]First line
[00:10.00][00:25.25]Repeated chorus
[00:15.125]Third line
";
        let lines = parse_lrc(input);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].timestamp, 5_500);
        assert_eq!(lines[0].duration, 4_500);
        assert_eq!(lines[0].text, "First line");

        assert_eq!(lines[1].timestamp, 10_000);
        assert_eq!(lines[1].duration, 5_125);
        assert_eq!(lines[1].text, "Repeated chorus");

        assert_eq!(lines[2].timestamp, 15_125);
        assert_eq!(lines[2].duration, 10_125);
        assert_eq!(lines[2].text, "Third line");

        assert_eq!(lines[3].timestamp, 25_250);
        assert_eq!(lines[3].duration, 0);
        assert_eq!(lines[3].text, "Repeated chorus");
    }

    #[test]
    fn parses_enhanced_word_timings() {
        let input = "[00:01.00]<00:01.00>don't <00:01.30>stop <00:01.60>now\n";
        let lines = parse_lrc(input);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "don't stop now");
        let words = lines[0].words.as_ref().expect("word timings");
        assert_eq!(words.len(), 3);
        assert_eq!(words[0].text, "don't");
        assert_eq!(words[0].timestamp, 1_000);
        assert_eq!(words[0].duration, 300);
        assert_eq!(words[1].text, "stop");
        assert_eq!(words[1].timestamp, 1_300);
        assert_eq!(words[1].duration, 300);
        assert_eq!(words[2].text, "now");
        assert_eq!(words[2].timestamp, 1_600);
        assert_eq!(words[2].duration, 0);
    }

    #[test]
    fn applies_lrc_offset() {
        let input = "[offset:500]\n[00:02.00]Line\n";
        let lines = parse_lrc(input);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].timestamp, 2_500);
    }
}
