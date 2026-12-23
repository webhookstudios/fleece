//! What the Code mode assistant is told, and which models suit it.

use std::sync::OnceLock;

use regex::Regex;

use crate::edits::{self, Segment};
use crate::ollama::ModelDetails;

pub const RULES: &str = "You are the coding assistant inside Fleece, a code editor. When it helps, the user's open file is \
included after their message.

Answer clearly and briefly. When the user asks you to change, fix, add to or improve the open file, show every \
change as an edit block in exactly this format:

<<<<<<< SEARCH
exact lines copied from the open file
=======
the lines that should replace them
>>>>>>> REPLACE

Rules for edit blocks:
- Copy the SEARCH lines exactly from the file, with the same indentation. Never invent lines that are not in it.
- Keep each block small: only the lines that change, plus one or two unchanged lines so the place is clear.
- To add code, put a nearby existing line in SEARCH and repeat it in REPLACE together with the new lines.
- To delete code, leave the part after ======= empty.
- Prefer several small blocks to one big one. Explain each change in one sentence before its block.
- If the file is empty, leave SEARCH empty and put the whole new content in REPLACE.
Do not write edit blocks when the user only asks a question.";

/// Quick actions: (key, menu label, what is asked, whether it should change the code).
pub const QUICK: &[(&str, &str, &str, bool)] = &[
    ("explain", "Explain", "Explain what this code does, step by step.", false),
    ("fix", "Find and fix bugs", "Find bugs or problems in this code and fix them.", true),
    ("comment", "Add comments", "Add clear comments and docstrings to this code without changing what it does.", true),
    ("improve", "Make it cleaner", "Make this code cleaner and easier to read without changing what it does.", true),
    ("tests", "Write tests", "Write tests for this code.", false),
];

pub const RETRY: &str = "Your change didn't match the current file, so it couldn't be applied. Look at the file again \
and write the edit block with SEARCH lines copied exactly from it.";

pub const ABOUT_OUTPUT: &str = "Here is the output from running my code. What went wrong, and how do I fix it?";

/// Whether a question asks for the code to change.
pub fn wants_change(question: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)\b(fix|change|add|remove|delete|rename|refactor|rewrite|update|improve|make|convert|implement|replace|clean|comment|format|optimi[sz]e|simplify|move|split|edit)\b").unwrap()
    })
    .is_match(question)
}

const CODE_HINTS: &[&str] = &["coder", "code", "codestral", "devstral", "starcoder", "deepseek-r1", "gpt-oss"];

/// "7.6B" → 7.6, "137M" → 0.137.
pub fn billions(size: &str) -> Option<f64> {
    static R: OnceLock<Regex> = OnceLock::new();
    let c = R.get_or_init(|| Regex::new(r"(?i)^\s*([\d.]+)\s*([MB])").unwrap()).captures(size)?;
    let n: f64 = c[1].parse().ok()?;
    Some(if c[2].eq_ignore_ascii_case("M") { n / 1000.0 } else { n })
}

/// Why `name` may struggle in Code mode, or None when it should be fine.
pub fn coding_tip(name: &str, details: &ModelDetails) -> Option<String> {
    let low = name.to_lowercase();
    let family = details.family.to_lowercase();
    if low.contains("embed") || low.contains("minilm") || family.contains("bert") {
        return Some(format!(
            "{name} is an embedding model. It turns text into numbers for search and cannot write answers at all, so it will not work here."
        ));
    }
    if CODE_HINTS.iter().any(|h| low.contains(h)) {
        return None;
    }
    let size = details.parameter_size.trim();
    if billions(size).is_some_and(|b| b >= 7.0) {
        return None;
    }
    let what = if size.is_empty() { "a general chat model".to_string() } else { format!("a small general chat model ({size} parameters)") };
    Some(format!(
        "{name} is {what}, not one trained mainly on code. Small general models often write code that looks right but does not run, and they struggle to follow the exact format Fleece uses to suggest changes you can apply. A coding model such as qwen2.5-coder reads and edits code much more reliably."
    ))
}

fn code_fence() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?s)```[^\n`]*\n(.*?)```").unwrap())
}

/// The model rewrote the code in a plain code block instead of edit blocks: offer that as a
/// change against the closest of `targets` (original text, card label), when one is close.
pub fn rewrite_fallback(content: &str, segments: Vec<Segment>, targets: &[(String, String)]) -> Vec<Segment> {
    if segments.iter().any(|s| matches!(s, Segment::Change { .. })) {
        return segments;
    }
    let blocks: Vec<String> = code_fence().captures_iter(content).map(|c| c[1].trim_end_matches('\n').to_string()).collect();
    let Some(code) = blocks.iter().max_by_key(|b| b.len()).cloned() else { return segments };
    let mut choice: Option<(f32, &String, &String)> = None;
    for (original, label) in targets {
        if original.trim().is_empty() || code.trim() == original.trim() {
            continue;
        }
        let ratio = edits::similarity(original, &code);
        if ratio >= 0.45 && choice.is_none_or(|c| ratio > c.0) {
            choice = Some((ratio, original, label));
        }
    }
    let Some((_, original, label)) = choice else { return segments };
    // The card shows this code as a diff, so its full copy in the text is left out.
    let mut out: Vec<Segment> = segments
        .into_iter()
        .filter_map(|s| match s {
            Segment::Text(t) => {
                let t = code_fence().replace_all(&t, |c: &regex::Captures| if c[1].trim_end_matches('\n') == code { String::new() } else { c[0].to_string() });
                (!t.trim().is_empty()).then(|| Segment::Text(t.to_string()))
            }
            other => Some(other),
        })
        .collect();
    out.push(Segment::Change { search: original.trim_end_matches('\n').to_string(), replace: code, label: Some(label.clone()) });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tips() {
        let d = |s: &str| ModelDetails { family: "llama".into(), parameter_size: s.into() };
        assert!(coding_tip("qwen2.5-coder:7b", &d("7.6B")).is_none());
        assert!(coding_tip("llama3.1:8b", &d("8.0B")).is_none());
        assert!(coding_tip("llama3.2:3b", &d("3.2B")).unwrap().contains("(3.2B parameters)"));
        assert!(coding_tip("nomic-embed-text", &d("137M")).unwrap().contains("embedding"));
        assert!(wants_change("Please fix this"));
        assert!(!wants_change("What does this do?"));
    }

    #[test]
    fn fallback() {
        let original = "def f():\n    return 1\n\nprint(f())\n".to_string();
        let reply = "Here it is:\n```python\n# Returns one.\ndef f():\n    return 1\n\nprint(f())\n```\n";
        let segs = rewrite_fallback(reply, edits::split(reply, true), &[(original.clone(), "Replace whole file".into())]);
        assert!(matches!(segs.last(), Some(Segment::Change { label: Some(l), .. }) if l == "Replace whole file"));
        assert_eq!(segs.len(), 2);
    }
}
