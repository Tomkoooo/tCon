//! Spots Claude Code's usage-limit message in a terminal's output ("Claude usage limit
//! reached", "5-hour limit reached ∙ resets 3pm", the older "…|1735689600" form) so tCon can
//! pause the task queue and resume the agent after the reset. It also picks up the usage
//! warnings Claude Code prints before that ("You've used 90% of your weekly limit ∙ resets…",
//! "Approaching usage limit"), which is the only usage figure tCon sees: reading the account's
//! OAuth token to ask the API would mean touching Claude's credentials (see SECURITY.md).
//!
//! Only Claude Code's own UI lines count: the phrase has to start the line (after the TUI's
//! box and bullet characters) or a footer column. An agent printing source code, logs or task
//! notes that merely mention "usage limit" must not pause the board or fake a usage figure.
use chrono::{DateTime, Local, NaiveTime, TimeZone};
use serde::Serialize;

use crate::ansi::strip_ansi;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LimitHit {
    /// The message line as shown.
    pub message: String,
    /// When the limit resets (unix seconds), if the message says.
    pub reset_at: Option<i64>,
    /// Which limit: "session" (5-hour) or "weekly".
    pub window: &'static str,
}

/// A usage warning before the limit: "You've used 90% of your weekly limit ∙ resets Oct 9 at 1pm".
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageNote {
    pub message: String,
    /// Percent of the limit used, when the message says ("Approaching usage limit" doesn't).
    pub percent: Option<u8>,
    pub reset_at: Option<i64>,
    /// Which limit: "session" (5-hour) or "weekly".
    pub window: &'static str,
}

/// What one chunk of output revealed.
#[derive(Default, Debug)]
pub struct Scan {
    pub hit: Option<LimitHit>,
    pub usage: Option<UsageNote>,
}

const TAIL: usize = 400;
const MIN_GAP_SECS: i64 = 120;
/// The TUI redraws the same warning often; repeat an unchanged one only this rarely.
const USAGE_REPEAT_SECS: i64 = 600;

#[derive(Default)]
pub struct LimitScanner {
    tail: String,
    last_hit: Option<i64>,
    last_usage: Option<(String, i64)>,
}

impl LimitScanner {
    /// Returns a hit at most once per couple of minutes per terminal, and a usage warning
    /// when it's new or changed.
    pub fn feed(&mut self, chunk: &[u8]) -> Scan {
        let text = String::from_utf8_lossy(chunk);
        let mut buf = std::mem::take(&mut self.tail);
        buf.push_str(&text);
        // Cheap pre-check (the tail is short), also catching a word split across reads.
        let relevant = buf.to_ascii_lowercase().contains("limit");
        let now_dt = Local::now();
        let plain = if relevant {
            plain_text(&buf)
        } else {
            String::new()
        };
        let hit = if relevant {
            detect(&plain, now_dt)
        } else {
            None
        };
        let usage = if relevant && hit.is_none() {
            detect_usage(&plain, now_dt)
        } else {
            None
        };
        // Keep the end for messages split across reads.
        let cut = buf.len().saturating_sub(TAIL);
        let cut = (cut..buf.len())
            .find(|&i| buf.is_char_boundary(i))
            .unwrap_or(buf.len());
        self.tail = buf[cut..].to_string();
        let now = now_dt.timestamp();
        let mut scan = Scan::default();
        if let Some(u) = usage {
            let repeat = self
                .last_usage
                .as_ref()
                .is_some_and(|(m, t)| *m == u.message && now - t < USAGE_REPEAT_SECS);
            if !repeat {
                self.last_usage = Some((u.message.clone(), now));
                scan.usage = Some(u);
            }
        }
        let Some(hit) = hit else { return scan };
        if self.last_hit.is_some_and(|t| now - t < MIN_GAP_SECS) {
            return scan;
        }
        self.last_hit = Some(now);
        self.tail.clear();
        scan.hit = Some(hit);
        scan
    }
}

/// Longest line Claude Code prints for these notices; longer lines are someone else's text.
const MAX_LINE: usize = 160;
/// Characters the TUI puts in front of a notice.
const LEAD: &[char] = &['⎿', '•', '∙', '·', '│', '●', '✻', '⚠', '*', ' ', '\t'];

/// Lines of plain text split into the TUI's columns (runs of 4+ spaces or a box border),
/// each trimmed of the leading bullet characters, newest line last.
fn segments(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut prev = "";
        for col in line.split(['│', '\r']).flat_map(|c| c.split("    ")) {
            let seg = col.trim().trim_start_matches(LEAD).trim();
            if seg.is_empty() {
                continue;
            }
            // "246 +  text": a line of a file or diff being shown, not a notice.
            let numbered = line_marker(prev)
                || seg
                    .split_once("  ")
                    .is_some_and(|(head, _)| line_marker(head));
            if !numbered
                && seg.len() >= 10
                && seg.len() <= MAX_LINE
                && seg.to_ascii_lowercase().contains("limit")
            {
                out.push(seg.to_string());
            }
            prev = seg;
        }
    }
    out
}

/// "246", "246 +", "12 -", "+": a line number or diff marker in front of shown file text.
fn line_marker(s: &str) -> bool {
    let s = s.trim().trim_end_matches(['+', '-']).trim_end();
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Quotes, backticks or code punctuation: the text is being shown, not said by Claude Code.
fn looks_quoted(seg: &str) -> bool {
    seg.contains(['"', '`', ';', '{', '}', '=']) || seg.contains("//") || seg.contains("\\n")
}

fn window_of(phrase: &str) -> &'static str {
    if phrase.contains("week") {
        "weekly"
    } else {
        "session"
    }
}

/// Limit names Claude Code uses: "5-hour", "weekly", "Opus weekly", "session", "usage".
fn limit_name(name: &str) -> bool {
    let words: Vec<&str> = name.split_whitespace().collect();
    !words.is_empty()
        && words.len() <= 3
        && words.iter().all(|w| {
            [
                "5-hour", "5h", "weekly", "week", "session", "usage", "opus", "sonnet", "claude",
                "ai", "daily", "all", "models",
            ]
            .contains(w)
        })
}

/// "5-hour limit reached ∙ resets 3pm", "You've hit your weekly limit", "Claude AI usage limit
/// reached|1735689600" → the limit's window.
fn hit_phrase(lower: &str) -> Option<&'static str> {
    let l = lower.replace('’', "'");
    for p in [
        "you've hit your ",
        "you have hit your ",
        "you've reached your ",
        "you have reached your ",
    ] {
        if let Some(rest) = l.strip_prefix(p) {
            let (name, _) = rest.split_once(" limit")?;
            return limit_name(name).then(|| window_of(name));
        }
    }
    let (name, rest) = l.split_once(" limit reached")?;
    // "… limit reached" ends the phrase: end of line, "∙ resets…", ". Your limit…", "|ts".
    let tail_ok = rest.is_empty() || rest.starts_with([' ', '.', '|', ',', '!']);
    (tail_ok && limit_name(name)).then(|| window_of(name))
}

/// "You've used 85% of your 5-hour limit", "Approaching weekly limit" → (window, percent).
fn usage_phrase(lower: &str) -> Option<(&'static str, Option<u8>)> {
    let l = lower.replace('’', "'");
    for p in ["you've used ", "you have used "] {
        if let Some(rest) = l.strip_prefix(p) {
            let (num, rest) = rest.split_once("% of your ")?;
            let pct = num.trim().parse::<u32>().ok().filter(|p| *p <= 100)? as u8;
            let (name, _) = rest.split_once(" limit")?;
            return limit_name(name).then(|| (window_of(name), Some(pct)));
        }
    }
    let rest = l.strip_prefix("approaching ")?;
    let rest = rest.strip_prefix("your ").unwrap_or(rest);
    let (name, _) = rest.split_once(" limit")?;
    limit_name(name).then(|| (window_of(name), None))
}

/// Find a usage warning ("You've used 85% of your 5-hour limit", "Approaching usage limit") in plain text.
pub fn detect_usage(text: &str, now: DateTime<Local>) -> Option<UsageNote> {
    segments(text).into_iter().rev().find_map(|seg| {
        if looks_quoted(&seg) {
            return None;
        }
        let (window, percent) = usage_phrase(&seg.to_ascii_lowercase())?;
        Some(UsageNote {
            reset_at: reset_time(&seg, now),
            percent,
            window,
            message: seg,
        })
    })
}

/// Find a usage-limit message in plain text.
pub fn detect(text: &str, now: DateTime<Local>) -> Option<LimitHit> {
    segments(text).into_iter().rev().find_map(|seg| {
        if looks_quoted(&seg) {
            return None;
        }
        let window = hit_phrase(&seg.to_ascii_lowercase())?;
        Some(LimitHit {
            reset_at: reset_time(&seg, now),
            window,
            message: seg,
        })
    })
}

/// Cursor-forward moves (`ESC[5C`) stand in for spaces in the TUI's redraws; keep them as
/// spaces so the columns stay apart once the escape codes are stripped.
fn plain_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("\x1b[") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if after[digits..].starts_with('C') {
            let n = after[..digits].parse::<usize>().unwrap_or(1).clamp(1, 200);
            out.extend(std::iter::repeat_n(' ', n));
            rest = &after[digits + 1..];
        } else {
            out.push_str("\x1b[");
            rest = after;
        }
    }
    out.push_str(rest);
    strip_ansi(&out)
}

/// "…|1735689600", "resets 3pm", "resets at 3:30 PM", "reset at 15:00" → the next such moment.
pub fn reset_time(msg: &str, now: DateTime<Local>) -> Option<i64> {
    if let Some((_, rest)) = msg.rsplit_once('|')
        && let Ok(ts) = rest.trim().parse::<i64>()
    {
        return Some(ts);
    }
    let lower = msg.to_ascii_lowercase();
    let at = lower.find("reset")?;
    let after = &lower[at..];
    // first token that looks like a time
    for raw in after
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == ',' || c == '.')
        .skip(1)
    {
        let tok = raw.trim();
        if tok.is_empty() || tok == "at" || tok == "s" {
            continue;
        }
        if let Some(t) = parse_clock(tok, after) {
            if let Some(date) = month_day(after, now) {
                return Local
                    .from_local_datetime(&date.and_time(t))
                    .single()
                    .map(|w| w.timestamp());
            }
            let today = now.date_naive().and_time(t);
            let mut when = Local.from_local_datetime(&today).single()?;
            if when <= now {
                when += chrono::Duration::days(1);
            }
            return Some(when.timestamp());
        }
    }
    None
}

/// "resets oct 9 at 1pm" → Oct 9 of this year (next year if that's already past).
fn month_day(after: &str, now: DateTime<Local>) -> Option<chrono::NaiveDate> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let toks: Vec<&str> = after
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .collect();
    for w in toks.windows(2) {
        let Some(m) = MONTHS.iter().position(|m| w[0].starts_with(m)) else {
            continue;
        };
        let Ok(d) = w[1]
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse::<u32>()
        else {
            continue;
        };
        use chrono::Datelike;
        let mut date = chrono::NaiveDate::from_ymd_opt(now.year(), m as u32 + 1, d)?;
        if date < now.date_naive() {
            date = chrono::NaiveDate::from_ymd_opt(now.year() + 1, m as u32 + 1, d)?;
        }
        return Some(date);
    }
    None
}

fn parse_clock(tok: &str, context: &str) -> Option<NaiveTime> {
    let (num, mut pm, mut am) = (
        tok.trim_end_matches("am").trim_end_matches("pm"),
        tok.ends_with("pm"),
        tok.ends_with("am"),
    );
    if !pm && !am {
        // "3 pm" split into two tokens
        let rest = context
            .split_once(tok)
            .map(|x| x.1.trim_start())
            .unwrap_or("");
        pm = rest.starts_with("pm");
        am = rest.starts_with("am");
    }
    let (h, m) = match num.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (num.parse::<u32>().ok()?, 0),
    };
    if !(pm || am || num.contains(':')) {
        return None;
    }
    let h = match (pm, am, h) {
        (true, _, 12) => 12,
        (true, _, h) => h + 12,
        (_, true, 12) => 0,
        (_, _, h) => h,
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local
            .from_local_datetime(
                &chrono::NaiveDate::from_ymd_opt(2026, 11, 27)
                    .unwrap()
                    .and_hms_opt(h, m, 0)
                    .unwrap(),
            )
            .single()
            .unwrap()
    }

    #[test]
    fn detects_messages() {
        let now = at(13, 0);
        let h = detect(
            "  ⎿  5-hour limit reached ∙ resets 3pm (Europe/Budapest)\n> ",
            now,
        )
        .unwrap();
        assert!(h.message.starts_with("5-hour limit reached"));
        assert_eq!(h.reset_at, Some(at(15, 0).timestamp()));
        let h = detect(
            "Claude usage limit reached. Your limit will reset at 3:30 PM.",
            now,
        )
        .unwrap();
        assert_eq!(h.reset_at, Some(at(15, 30).timestamp()));
        let h = detect("Weekly limit reached ∙ resets Dec 1 at 1pm", now).unwrap();
        let dec1 = Local
            .from_local_datetime(
                &chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
                    .unwrap()
                    .and_hms_opt(13, 0, 0)
                    .unwrap(),
            )
            .single()
            .unwrap();
        assert_eq!(h.reset_at, Some(dec1.timestamp()));
        let h = detect("Claude AI usage limit reached|1735689600", now).unwrap();
        assert_eq!(h.reset_at, Some(1735689600));
        // Earlier today → tomorrow.
        assert_eq!(
            detect("usage limit reached, resets 9am", now)
                .unwrap()
                .reset_at,
            Some(at(9, 0).timestamp() + 86400)
        );
        assert!(detect("rate limiting middleware added", now).is_none());
        assert!(detect("no limits here", now).is_none());
    }

    #[test]
    fn scanner_joins_split_chunks_and_throttles() {
        let mut s = LimitScanner::default();
        assert!(s.feed(b"\x1b[31mClaude usage li").hit.is_none());
        assert!(s.feed(b"mit reached, resets 3pm\r\n").hit.is_some());
        assert!(
            s.feed(b"Claude usage limit reached, resets 3pm\r\n")
                .hit
                .is_none()
        );
    }

    #[test]
    fn detects_usage_warnings() {
        let now = at(13, 0);
        let u = detect_usage(
            "  ⎿ You've used 85% of your 5-hour limit ∙ resets 3pm\n",
            now,
        )
        .unwrap();
        assert_eq!(u.percent, Some(85));
        assert_eq!(u.reset_at, Some(at(15, 0).timestamp()));
        let u = detect_usage("Approaching usage limit · resets at 10pm", now).unwrap();
        assert_eq!(u.percent, None);
        assert_eq!(u.reset_at, Some(at(22, 0).timestamp()));
        let u = detect_usage(
            "You've used 92% of your weekly limit · resets Dec 1 at 1pm",
            now,
        )
        .unwrap();
        let dec1 = Local
            .from_local_datetime(
                &chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
                    .unwrap()
                    .and_hms_opt(13, 0, 0)
                    .unwrap(),
            )
            .single()
            .unwrap();
        assert_eq!(u.reset_at, Some(dec1.timestamp()));
        assert!(detect_usage("memory usage at 85% of the container limit", now).is_none());
        assert!(detect_usage("we hit 50% coverage", now).is_none());
    }

    #[test]
    fn reports_the_window() {
        let now = at(13, 0);
        assert_eq!(
            detect("⎿ Weekly limit reached ∙ resets Dec 1 at 1pm", now)
                .unwrap()
                .window,
            "weekly"
        );
        assert_eq!(
            detect("⎿ Opus weekly limit reached ∙ resets Dec 1 at 1pm", now)
                .unwrap()
                .window,
            "weekly"
        );
        assert_eq!(
            detect("5-hour limit reached ∙ resets 3pm", now)
                .unwrap()
                .window,
            "session"
        );
        assert_eq!(
            detect("You've hit your weekly limit · resets Dec 1 at 1pm", now)
                .unwrap()
                .window,
            "weekly"
        );
        assert_eq!(
            detect("You’ve hit your session limit · resets 3pm", now)
                .unwrap()
                .window,
            "session"
        );
        assert_eq!(
            detect_usage("You've used 92% of your weekly limit · resets Dec 1", now)
                .unwrap()
                .window,
            "weekly"
        );
        assert_eq!(
            detect_usage("Approaching weekly limit", now)
                .unwrap()
                .window,
            "weekly"
        );
        assert_eq!(
            detect_usage("Approaching usage limit · resets at 10pm", now)
                .unwrap()
                .window,
            "session"
        );
    }

    #[test]
    fn finds_notices_in_a_footer_column() {
        let now = at(13, 0);
        let u = detect_usage(
            "  ? for shortcuts                         Approaching usage limit · resets at 10pm\n",
            now,
        )
        .unwrap();
        assert!(u.message.starts_with("Approaching usage limit"));
        let mut s = LimitScanner::default();
        let u = s.feed(b"\x1b[2K? for shortcuts\x1b[30CYou've used 85% of your 5-hour limit \xe2\x88\x99 resets 3pm\r\n").usage.unwrap();
        assert_eq!(u.percent, Some(85));
    }

    /// Text an agent prints while it works on tCon itself (source, tests, task notes) must not
    /// count as a limit or a usage reading (T-79).
    #[test]
    fn ignores_quoted_and_prose_mentions() {
        let now = at(13, 0);
        let noise = [
            r#"        let h = detect("  ⎿  5-hour limit reached ∙ resets 3pm (Europe/Budapest)\n> ", now).unwrap();"#,
            r#"        let u = detect_usage("You've used 92% of your weekly limit · resets Dec 1 at 1pm", now).unwrap();"#,
            r#"  assert.equal(limitWindow("Weekly limit reached ∙ resets Dec 1"), "weekly");"#,
            "    246 +  You've used 92% of your weekly limit · resets Dec 1 at 1pm",
            "  // \"5-hour limit reached ∙ resets 3pm\", the older \"…|1735689600\" form",
            "it set the task an agent that it hit usage limit but i can open the terminal",
            "- false \"limited\" agents: a fake \"Weekly limit reached … Dec 1\" blocks the queue",
            "● The usage limit reached state is now confirmed before pausing.",
            "● I checked whether the weekly limit reached 100% before.",
            "Agents are no longer marked as usage-limited because limit text appeared in a terminal",
            "## 5-hour limit reached",
            "> You've used 92% of your weekly limit",
            "We are approaching the rate limit of the API",
            "memory usage at 85% of the container limit",
        ];
        for line in noise {
            assert!(detect(line, now).is_none(), "hit: {line}");
            assert!(detect_usage(line, now).is_none(), "usage: {line}");
        }
    }

    #[test]
    fn scanner_reports_changed_usage_once() {
        let mut s = LimitScanner::default();
        assert_eq!(
            s.feed(b"You've used 80% of your weekly limit\r\n")
                .usage
                .and_then(|u| u.percent),
            Some(80)
        );
        assert!(s.feed(b"redraw\r\n").usage.is_none());
        assert_eq!(
            s.feed(b"You've used 90% of your weekly limit\r\n")
                .usage
                .and_then(|u| u.percent),
            Some(90)
        );
    }
}
