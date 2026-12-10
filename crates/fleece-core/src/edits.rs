//! Suggested code changes: finding them in a reply, and placing them in a file safely.
//!
//! The model writes each change as:
//!
//! ```text
//! <<<<<<< SEARCH
//! lines copied from the file
//! =======
//! the new lines
//! >>>>>>> REPLACE
//! ```
//!
//! Offsets are byte offsets into the file's text.

use std::sync::OnceLock;

use regex::Regex;

fn block() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?ms)^[ \t]*<{5,9} ?SEARCH[^\n]*\n(.*?)^[ \t]*={5,9}[ \t]*\n(.*?)^[ \t]*>{5,9} ?REPLACE[^\n]*$").unwrap()
    })
}

fn open_fence() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"```[^\n`]*\n[ \t]*$").unwrap())
}

fn close_fence() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^[ \t]*\n?[ \t]*```[ \t]*(?:\n|$)").unwrap())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Text(String),
    /// search, replace, and a label for the card (None = "Suggested change").
    Change { search: String, replace: String, label: Option<String> },
    /// A change is still being written (only while streaming).
    Pending,
}

fn trim(part: &str) -> String {
    part.strip_suffix('\n').unwrap_or(part).to_string()
}

/// Cuts a reply into text and changes. While streaming (`final_ == false`), an unfinished
/// change at the end becomes [`Segment::Pending`].
pub fn split(text: &str, final_: bool) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut pos = 0;
    for caps in block().captures_iter(text) {
        let m = caps.get(0).unwrap();
        if m.start() < pos {
            continue;
        }
        let before = open_fence().replace(&text[pos..m.start()], "").to_string();
        if !before.trim().is_empty() {
            out.push(Segment::Text(before));
        }
        out.push(Segment::Change { search: trim(&caps[1]), replace: trim(&caps[2]), label: None });
        pos = m.end();
        if let Some(c) = close_fence().find(&text[pos..]) {
            pos += c.end();
        }
    }
    let rest = &text[pos..];
    if !final_ {
        if let Some(start) = rest.find("<<<<<<<") {
            let head = open_fence().replace(&rest[..start], "").to_string();
            if !head.trim().is_empty() {
                out.push(Segment::Text(head));
            }
            out.push(Segment::Pending);
            return out;
        }
    }
    if !rest.trim().is_empty() {
        out.push(Segment::Text(rest.to_string()));
    }
    out
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Where a change goes: the byte range to replace, and a prefix to add to each replacement
/// line when the model dropped the file's indentation.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub start: usize,
    pub end: usize,
    pub reindent: String,
}

const TWICE: &str = "Those lines appear more than once in the file, so the right place is unclear.";

/// Finds `search` in `text`. The error says why it can't be placed.
pub fn locate(text: &str, search: &str) -> Result<Place, String> {
    if search.trim().is_empty() {
        if text.trim().is_empty() {
            return Ok(Place { start: 0, end: text.len(), reindent: String::new() });
        }
        return Err("The change does not say which lines to replace.".into());
    }
    let count = text.matches(search).count();
    if count == 1 {
        let start = text.find(search).unwrap();
        return Ok(Place { start, end: start + search.len(), reindent: String::new() });
    }
    if count > 1 {
        return Err(TWICE.into());
    }

    let lines: Vec<&str> = text.split('\n').collect();
    let mut wanted: Vec<&str> = search.split('\n').collect();
    while wanted.first().is_some_and(|l| l.trim().is_empty()) {
        wanted.remove(0);
    }
    while wanted.last().is_some_and(|l| l.trim().is_empty()) {
        wanted.pop();
    }
    let n = wanted.len();
    if n == 0 || n > lines.len() {
        return Err("Those lines aren't in the file any more.".into());
    }
    for strict in [true, false] {
        let norm = |l: &str| if strict { l.trim_end().to_string() } else { l.trim().to_string() };
        let target: Vec<String> = wanted.iter().map(|l| norm(l)).collect();
        let hits: Vec<usize> = (0..=lines.len() - n).filter(|&i| lines[i..i + n].iter().map(|l| norm(l)).eq(target.iter().cloned())).collect();
        if hits.len() > 1 {
            return Err(TWICE.into());
        }
        if let Some(&i) = hits.first() {
            let start: usize = lines[..i].iter().map(|l| l.len() + 1).sum();
            let end = start + lines[i..i + n].join("\n").len();
            let mut reindent = String::new();
            if !strict {
                let first_file = lines[i..i + n].iter().find(|l| !l.trim().is_empty()).copied().unwrap_or("");
                let first_search = wanted.iter().find(|l| !l.trim().is_empty()).copied().unwrap_or("");
                let (fi, si) = (indent(first_file), indent(first_search));
                if fi.len() > si.len() && fi.ends_with(si) {
                    reindent = fi[..fi.len() - si.len()].to_string();
                }
            }
            return Ok(Place { start, end, reindent });
        }
    }
    Err("Those lines aren't in the file any more.".into())
}

pub fn reindent(replace: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return replace.to_string();
    }
    replace.split('\n').map(|l| if l.trim().is_empty() { l.to_string() } else { format!("{prefix}{l}") }).collect::<Vec<_>>().join("\n")
}

/// Applies a change to `text`. Returns the new text and the byte range of the new lines.
pub fn apply(text: &str, search: &str, replace: &str) -> Result<(String, std::ops::Range<usize>), String> {
    let place = locate(text, search)?;
    let new = reindent(replace, &place.reindent);
    let mut end = place.end;
    if new.is_empty() && text[end..].starts_with('\n') {
        end += 1; // a deletion takes its line break with it
    }
    let out = format!("{}{}{}", &text[..place.start], new, &text[end..]);
    Ok((out, place.start..place.start + new.len()))
}

/// One line of a change card's diff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DiffKind {
    Same,
    Removed,
    Added,
}

/// The lines a change card shows: two lines of context around each change.
pub fn diff(search: &str, replace: &str) -> Vec<(DiffKind, String)> {
    let d = similar::TextDiff::from_lines(search, replace);
    let mut out = Vec::new();
    for group in d.grouped_ops(2) {
        for op in group {
            for change in d.iter_changes(&op) {
                let kind = match change.tag() {
                    similar::ChangeTag::Equal => DiffKind::Same,
                    similar::ChangeTag::Delete => DiffKind::Removed,
                    similar::ChangeTag::Insert => DiffKind::Added,
                };
                out.push((kind, change.value().trim_end_matches('\n').to_string()));
            }
        }
    }
    if out.is_empty() && !replace.is_empty() {
        out = replace.split('\n').map(|l| (DiffKind::Added, l.to_string())).collect();
    }
    out
}

/// How alike two texts are, from 0 to 1 (line by line).
pub fn similarity(a: &str, b: &str) -> f32 {
    similar::TextDiff::from_lines(a, b).ratio()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = "Fix the loop.\n```python\n<<<<<<< SEARCH\n    for i in range(len(xs) - 1):\n=======\n    for i in range(len(xs)):\n>>>>>>> REPLACE\n```\nDone.";

    #[test]
    fn splits_reply() {
        let s = split(REPLY, true);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], Segment::Text("Fix the loop.\n".into()));
        assert!(matches!(&s[1], Segment::Change { search, .. } if search == "    for i in range(len(xs) - 1):"));
        assert_eq!(s[2], Segment::Text("Done.".into()));
        let partial = split("Here:\n<<<<<<< SEARCH\nabc", false);
        assert_eq!(partial, vec![Segment::Text("Here:\n".into()), Segment::Pending]);
    }

    #[test]
    fn places_changes() {
        let file = "def f(xs):\n    total = 0\n    for i in range(len(xs) - 1):\n        total += xs[i]\n    return total\n";
        let (out, _) = apply(file, "    for i in range(len(xs) - 1):", "    for i in range(len(xs)):").unwrap();
        assert!(out.contains("range(len(xs)):"));
        // The model dropped the indentation: still found, and the new line gets it back.
        let (out, _) = apply(file, "total = 0\nfor i in range(len(xs) - 1):", "total = 0\nfor x in xs:").unwrap();
        assert!(out.contains("    for x in xs:"), "{out}");
        // A deletion takes its line break.
        let (out, _) = apply(file, "    total = 0", "").unwrap();
        assert!(out.starts_with("def f(xs):\n    for"));
        assert!(locate(file, "nope").is_err());
        assert_eq!(locate("a\na\n", "a").unwrap_err(), TWICE);
        assert!(apply("", "", "new file").is_ok());
    }

    #[test]
    fn diffs() {
        let d = diff("a\nb\nc", "a\nB\nc");
        assert!(d.contains(&(DiffKind::Removed, "b".into())));
        assert!(d.contains(&(DiffKind::Added, "B".into())));
    }
}
