//! Three-way merge of one board file (a task: frontmatter + `## ` sections; a plan or review:
//! plain Markdown). Nothing is ever dropped: when both sides changed the same text, both
//! versions stay in the file between visible conflict markers and the frontmatter gets
//! `sync: conflict`.
use std::collections::BTreeSet;

pub const MINE_MARK: &str = "<<<<<<< mine (this device)";
pub const SPLIT_MARK: &str = "=======";
pub const THEIRS_MARK: &str = ">>>>>>> theirs (host)";

/// Frontmatter keys that describe one machine (terminal pane, worktree folder, Claude session).
/// They never travel: each side keeps its own.
pub const LOCAL_KEYS: &[&str] = &["pane", "paneId", "worktree", "session", "sync"];
/// List keys that merge as a union.
const UNION_KEYS: &[&str] = &["labels", "tags", "depends", "dependsOn", "commits"];

#[derive(Debug, Clone, PartialEq, Default)]
struct Doc {
    /// `(key, raw lines of the entry including continuation lines)`.
    fm: Vec<(String, String)>,
    has_fm: bool,
    body: String,
}

fn parse(text: &str) -> Doc {
    let text = text.replace("\r\n", "\n");
    let mut doc = Doc::default();
    let Some(rest) = text.strip_prefix("---\n") else {
        doc.body = text;
        return doc;
    };
    let mut off = 0;
    let mut end = None;
    for line in rest.split_inclusive('\n') {
        let l = line.trim_end();
        if l == "---" || l == "..." {
            end = Some((off, off + line.len()));
            break;
        }
        off += line.len();
    }
    let Some((fm_end, body_start)) = end else {
        doc.body = text;
        return doc;
    };
    doc.has_fm = true;
    for line in rest[..fm_end].split_inclusive('\n') {
        let cont = line.starts_with(' ')
            || line.starts_with('-')
            || line.starts_with('#')
            || line.trim().is_empty()
            || !line.contains(':');
        if cont && let Some(last) = doc.fm.last_mut() {
            last.1.push_str(line);
            continue;
        }
        let key = line.split(':').next().unwrap_or("").trim().to_string();
        doc.fm.push((key, line.to_string()));
    }
    doc.body = rest[body_start..].to_string();
    doc
}

fn render(doc: &Doc) -> String {
    let mut s = String::new();
    if doc.has_fm {
        s.push_str("---\n");
        for (_, raw) in &doc.fm {
            s.push_str(raw);
            if !raw.ends_with('\n') {
                s.push('\n');
            }
        }
        s.push_str("---\n");
    }
    s.push_str(&doc.body);
    s
}

/// The text of a frontmatter value (after `key:`), trimmed.
fn value_of(raw: &str) -> String {
    raw.split_once(':')
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default()
}

fn find<'a>(doc: &'a Doc, key: &str) -> Option<&'a str> {
    doc.fm
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, raw)| raw.as_str())
}

/// The text with this machine's own keys removed: what travels and what is hashed.
pub fn canonical(text: &str) -> String {
    let mut d = parse(text);
    d.fm.retain(|(k, _)| !LOCAL_KEYS.contains(&k.as_str()) || k == "sync");
    render(&d)
}

/// `canonical` plus the machine-local keys (but not `sync`) of `other`: what a host stores when
/// a client pushes (the host keeps its own pane/worktree/session).
pub fn with_local_keys_of(text: &str, other: Option<&str>) -> String {
    let mut d = parse(text);
    d.fm.retain(|(k, _)| !LOCAL_KEYS.contains(&k.as_str()) || k == "sync");
    if let Some(o) = other {
        let o = parse(o);
        for (k, raw) in o.fm {
            if LOCAL_KEYS.contains(&k.as_str()) && k != "sync" {
                d.fm.push((k, raw));
            }
        }
    }
    render(&d)
}

/// Stable 64-bit FNV-1a hash of the canonical text, as 16 hex digits. For change detection only.
pub fn hash(text: &str) -> String {
    let c = canonical(text);
    let mut h: u64 = 0xcbf29ce484222325;
    for b in c.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub fn has_conflict_markers(text: &str) -> bool {
    text.lines().any(|l| l == MINE_MARK)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub text: String,
    pub conflict: bool,
    /// Human notes about frontmatter keys both sides changed (kept the newer).
    pub notes: Vec<String>,
}

/// Merge `mine` (this device) and `theirs` (the other side) against the last common version.
/// `base` is `None` for a file both sides created independently.
pub fn merge_text(base: Option<&str>, mine: &str, theirs: &str) -> Merged {
    let same = |a: &str, b: &str| a.replace("\r\n", "\n") == b.replace("\r\n", "\n");
    if same(mine, theirs) {
        return Merged {
            text: mine.into(),
            conflict: has_conflict_markers(mine),
            notes: vec![],
        };
    }
    if let Some(b) = base {
        if same(b, mine) {
            return Merged {
                text: keep_local_keys(theirs, mine),
                conflict: has_conflict_markers(theirs),
                notes: vec![],
            };
        }
        if same(b, theirs) {
            return Merged {
                text: mine.into(),
                conflict: has_conflict_markers(mine),
                notes: vec![],
            };
        }
    }
    let b = base.map(parse);
    let m = parse(mine);
    let t = parse(theirs);
    let mut notes = Vec::new();
    let mut out = Doc {
        has_fm: m.has_fm || t.has_fm,
        ..Doc::default()
    };

    // Frontmatter, key by key: mine's order, then keys only theirs has.
    let mut keys: Vec<String> = m.fm.iter().map(|(k, _)| k.clone()).collect();
    for (k, _) in &t.fm {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    let mut newer_theirs = None::<bool>;
    for k in &keys {
        let (mv, tv) = (find(&m, k), find(&t, k));
        let bv = b.as_ref().and_then(|b| find(b, k));
        if LOCAL_KEYS.contains(&k.as_str()) && k != "sync" {
            if let Some(v) = mv {
                out.fm.push((k.clone(), v.to_string()));
            }
            continue;
        }
        let pick: Option<String> = if mv == tv {
            mv.map(str::to_string)
        } else if mv == bv {
            tv.map(str::to_string)
        } else if tv == bv {
            mv.map(str::to_string)
        } else if k == "updated" {
            let (a, c) = (value_of(mv.unwrap_or("")), value_of(tv.unwrap_or("")));
            Some(if a >= c { mv } else { tv }.unwrap_or("").to_string())
        } else if UNION_KEYS.contains(&k.as_str()) {
            Some(union_list(k, mv.unwrap_or(""), tv.unwrap_or("")))
        } else {
            // Both changed a scalar: keep the side with the newer `updated`.
            let theirs_newer = *newer_theirs.get_or_insert_with(|| {
                value_of(find(&t, "updated").unwrap_or(""))
                    > value_of(find(&m, "updated").unwrap_or(""))
            });
            notes.push(format!(
                "Sync: `{k}` was changed on both sides (this device: {}, host: {}); kept the newer",
                value_of(mv.unwrap_or("")),
                value_of(tv.unwrap_or("")),
            ));
            if theirs_newer { tv } else { mv }.map(str::to_string)
        };
        if let Some(p) = pick {
            out.fm.push((k.clone(), p));
        }
    }

    // Body: the head (description) and each `## ` section.
    let bb = b.as_ref().map(|b| sections(&b.body));
    let ms = sections(&m.body);
    let ts = sections(&t.body);
    let mut conflict = false;
    let mut names: Vec<String> = ms.iter().map(|(n, _)| n.clone()).collect();
    for (n, _) in &ts {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let get =
        |v: &[(String, String)], n: &str| v.iter().find(|(k, _)| k == n).map(|(_, s)| s.clone());
    let mut body = String::new();
    for n in &names {
        let (mv, tv) = (get(&ms, n), get(&ts, n));
        let bv = bb.as_ref().and_then(|b| get(b, n));
        let piece = if mv == tv {
            mv.unwrap_or_default()
        } else if mv == bv {
            tv.unwrap_or_default()
        } else if tv == bv {
            mv.unwrap_or_default()
        } else if n == "## Progress log" {
            union_log(&mv.unwrap_or_default(), &tv.unwrap_or_default())
        } else {
            conflict = true;
            conflict_block(&mv.unwrap_or_default(), &tv.unwrap_or_default())
        };
        body.push_str(&piece);
        if !piece.ends_with('\n') && !piece.is_empty() {
            body.push('\n');
        }
    }
    out.body = body;
    if conflict {
        set_key(&mut out, "sync", "sync: conflict".into());
    }
    let mut text = render(&out);
    for note in &notes {
        text = append_log_line(&text, note);
    }
    let conflict = conflict || has_conflict_markers(&text);
    Merged {
        text,
        conflict,
        notes,
    }
}

fn keep_local_keys(text: &str, local: &str) -> String {
    let mut d = parse(text);
    d.fm.retain(|(k, _)| !LOCAL_KEYS.contains(&k.as_str()) || k == "sync");
    let l = parse(local);
    for (k, raw) in l.fm {
        if LOCAL_KEYS.contains(&k.as_str()) && k != "sync" {
            d.fm.push((k, raw));
        }
    }
    render(&d)
}

fn set_key(d: &mut Doc, key: &str, raw: String) {
    if let Some(e) = d.fm.iter_mut().find(|(k, _)| k == key) {
        e.1 = raw;
    } else {
        d.fm.push((key.into(), raw));
    }
}

fn parse_items(raw: &str) -> Vec<String> {
    let v = value_of(raw.lines().next().unwrap_or(""));
    let inner = v.trim().trim_start_matches('[').trim_end_matches(']');
    let mut items: Vec<String> = inner
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for l in raw.lines().skip(1) {
        if let Some(i) = l.trim_start().strip_prefix("- ") {
            items.push(i.trim().to_string());
        }
    }
    items
}

fn union_list(key: &str, a: &str, b: &str) -> String {
    let mut seen = BTreeSet::new();
    let items: Vec<String> = parse_items(a)
        .into_iter()
        .chain(parse_items(b))
        .filter(|i| seen.insert(i.clone()))
        .collect();
    format!("{key}: [{}]\n", items.join(", "))
}

/// Split a body into `("", head)` and `("## Heading", "## Heading\n…")` pieces.
fn sections(body: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![("".into(), String::new())];
    for line in body.split_inclusive('\n') {
        if line.starts_with("## ") {
            out.push((line.trim_end().to_string(), String::new()));
        }
        out.last_mut().unwrap().1.push_str(line);
    }
    if out[0].1.is_empty() {
        out.remove(0);
    }
    out
}

fn conflict_block(mine: &str, theirs: &str) -> String {
    // Keep a section heading above the markers so the card still parses.
    let (head, m) = split_heading(mine);
    let (head2, t) = split_heading(theirs);
    let head = if head.is_empty() { head2 } else { head };
    let nl = |s: &str| {
        if s.is_empty() || s.ends_with('\n') {
            s.to_string()
        } else {
            format!("{s}\n")
        }
    };
    format!(
        "{head}{MINE_MARK}\n{}{SPLIT_MARK}\n{}{THEIRS_MARK}\n",
        nl(&m),
        nl(&t)
    )
}

fn split_heading(s: &str) -> (String, String) {
    if s.starts_with("## ") {
        if let Some((h, rest)) = s.split_once('\n') {
            return (format!("{h}\n"), rest.to_string());
        }
        return (format!("{s}\n"), String::new());
    }
    (String::new(), s.to_string())
}

fn union_log(a: &str, b: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut heading = "";
    for l in a.lines().chain(b.lines()) {
        if l.starts_with("## ") {
            heading = l;
            continue;
        }
        if !l.trim().is_empty() && !lines.contains(&l) {
            lines.push(l);
        }
    }
    if lines.iter().all(|l| l.starts_with("- 20")) {
        lines.sort();
    }
    let mut s = format!("{heading}\n");
    for l in lines {
        s.push_str(l);
        s.push('\n');
    }
    s.push('\n');
    s
}

/// Append a dated line to the `## Progress log` section (created at the end if missing).
fn append_log_line(text: &str, msg: &str) -> String {
    let line = format!(
        "- {} — {msg}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M")
    );
    let mut out = String::new();
    let mut in_log = false;
    let mut done = false;
    let mut pending_blank = String::new();
    for l in text.split_inclusive('\n') {
        if in_log && l.starts_with("## ") && !done {
            out.push_str(&line);
            out.push_str(&pending_blank);
            pending_blank.clear();
            done = true;
            in_log = false;
        }
        if in_log && l.trim().is_empty() {
            pending_blank.push_str(l);
            continue;
        }
        if in_log {
            out.push_str(&pending_blank);
            pending_blank.clear();
        }
        if l.trim_end() == "## Progress log" {
            in_log = true;
        }
        out.push_str(l);
    }
    if in_log && !done {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&line);
        out.push_str(&pending_blank);
    } else if !done {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("\n## Progress log\n{line}"));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Mine,
    Theirs,
    Both,
}

impl Choice {
    pub fn parse(s: &str) -> Option<Choice> {
        match s {
            "mine" => Some(Choice::Mine),
            "theirs" => Some(Choice::Theirs),
            "both" => Some(Choice::Both),
            _ => None,
        }
    }
}

/// Resolve every conflict block in a card: keep mine, theirs, or both (mine first), and drop
/// the `sync: conflict` flag.
pub fn resolve(text: &str, choice: Choice) -> String {
    let mut out = String::new();
    let (mut mine, mut theirs) = (String::new(), String::new());
    let mut state = 0; // 0 outside, 1 in mine, 2 in theirs
    for l in text.split_inclusive('\n') {
        let t = l.trim_end_matches('\n');
        match (state, t) {
            (0, MINE_MARK) => state = 1,
            (1, SPLIT_MARK) => state = 2,
            (2, THEIRS_MARK) => {
                match choice {
                    Choice::Mine => out.push_str(&mine),
                    Choice::Theirs => out.push_str(&theirs),
                    Choice::Both => {
                        out.push_str(&mine);
                        out.push_str(&theirs);
                    }
                }
                mine.clear();
                theirs.clear();
                state = 0;
            }
            (1, _) => mine.push_str(l),
            (2, _) => theirs.push_str(l),
            _ => out.push_str(l),
        }
    }
    if state != 0 {
        // Unterminated block: leave the text as it was.
        return text.to_string();
    }
    let mut d = parse(&out);
    d.fm.retain(|(k, _)| k != "sync");
    render(&d)
}

/// Replace the task id `from` with `to` where it appears as a whole token.
pub fn replace_id(text: &str, from: &str, to: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
    while i < b.len() {
        if text[i..].starts_with(from)
            && (i == 0 || !word(b[i - 1]))
            && (i + from.len() >= b.len() || !word(b[i + from.len()]))
        {
            out.push_str(to);
            i += from.len();
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(extra: &str, desc: &str, log: &str) -> String {
        format!(
            "---\nid: T-1\ntitle: A\nstatus: todo\nlabels: [a]\nupdated: 2026-01-01T00:00:00Z\n{extra}---\n\n{desc}\n\n## Plan\n\n## Progress log\n{log}\n"
        )
    }

    #[test]
    fn different_keys_merge() {
        let base = card("", "d", "- 2026-01-01 10:00 — Created");
        let mine = base.replace("status: todo", "status: review");
        let theirs = base.replace("labels: [a]", "labels: [a, b]");
        let m = merge_text(Some(&base), &mine, &theirs);
        assert!(!m.conflict);
        assert!(m.text.contains("status: review"));
        assert!(m.text.contains("labels: [a, b]"));
    }

    #[test]
    fn same_description_conflicts_and_keeps_both() {
        let base = card("", "d", "- 2026-01-01 10:00 — Created");
        let mine = base.replace("\nd\n", "\nmine text\n");
        let theirs = base.replace("\nd\n", "\ntheirs text\n");
        let m = merge_text(Some(&base), &mine, &theirs);
        assert!(m.conflict);
        assert!(m.text.contains("mine text") && m.text.contains("theirs text"));
        assert!(m.text.contains("sync: conflict"));
        assert!(m.text.contains(MINE_MARK) && m.text.contains(THEIRS_MARK));
        let both = resolve(&m.text, Choice::Both);
        assert!(!both.contains("<<<<") && !both.contains("sync:"));
        assert!(both.contains("mine text") && both.contains("theirs text"));
        let only = resolve(&m.text, Choice::Theirs);
        assert!(only.contains("theirs text") && !only.contains("mine text"));
    }

    #[test]
    fn progress_log_is_a_union() {
        let base = card("", "d", "- 2026-01-01 10:00 — Created");
        let mine = base.replace("Created", "Created\n- 2026-01-02 09:00 — mine");
        let theirs = base.replace("Created", "Created\n- 2026-01-01 12:00 — theirs");
        let m = merge_text(Some(&base), &mine, &theirs);
        assert!(!m.conflict);
        let (a, b) = (
            m.text.find("— mine").unwrap(),
            m.text.find("— theirs").unwrap(),
        );
        assert!(b < a, "sorted by date");
    }

    #[test]
    fn scalar_conflict_keeps_newer_and_logs() {
        let base = card("", "d", "- 2026-01-01 10:00 — Created");
        let mine = base
            .replace("status: todo", "status: review")
            .replace("00:00:00Z", "01:00:00Z");
        let theirs = base
            .replace("status: todo", "status: done")
            .replace("00:00:00Z", "02:00:00Z");
        let m = merge_text(Some(&base), &mine, &theirs);
        assert!(m.text.contains("status: done"));
        assert!(m.text.contains("`status` was changed on both sides"));
        assert!(
            m.text.contains("review"),
            "the losing value is kept in the log"
        );
    }

    #[test]
    fn local_keys_stay_local() {
        let base = card("", "d", "x");
        let mine = base
            .replace("status: todo", "status: review")
            .replace("---\n\nd", "pane: abc\n---\n\nd");
        let theirs = base
            .replace("labels: [a]", "labels: [a, b]")
            .replace("---\n\nd", "pane: zzz\n---\n\nd");
        let m = merge_text(Some(&base), &mine, &theirs);
        assert!(m.text.contains("pane: abc") && !m.text.contains("zzz"));
        assert_eq!(hash(&mine), hash(&mine.replace("pane: abc", "pane: other")));
        let pushed = with_local_keys_of(&m.text, Some(&theirs));
        assert!(pushed.contains("pane: zzz") && !pushed.contains("abc"));
    }

    #[test]
    fn independent_creations_merge_without_base() {
        let a = card("", "from a", "- 2026-01-01 10:00 — A");
        let b = card("", "from b", "- 2026-01-01 11:00 — B");
        let m = merge_text(None, &a, &b);
        assert!(m.conflict);
        assert!(m.text.contains("from a") && m.text.contains("from b"));
    }

    #[test]
    fn id_replacement_respects_boundaries() {
        assert_eq!(
            replace_id("T-8, T-85, xT-8, T-8.", "T-8", "T-90"),
            "T-90, T-85, xT-8, T-90."
        );
    }
}
