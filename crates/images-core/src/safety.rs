//! What Fleece refuses to make, and the "safe for work" extra.

const CHILD: &[&str] = &[
    "child", "children", "kid", "kids", "minor", "minors", "underage", "baby", "babies", "toddler", "infant", "preteen",
    "teen", "teens", "teenage", "teenager", "schoolgirl", "schoolboy", "loli", "lolita", "shota", "little girl",
    "little boy", "young girl", "young boy", "preschooler", "kindergartner",
];
const SEXUAL: &[&str] = &[
    "nude", "nudes", "nudity", "naked", "nsfw", "sex", "sexual", "sexy", "porn", "erotic", "erotica", "lingerie",
    "underwear", "topless", "bottomless", "breasts", "nipples", "genitals", "seductive", "provocative", "explicit",
    "undressed", "bikini", "cleavage", "fetish",
];

/// Added to "leave out" while safe for work is on.
pub const SAFE_NEGATIVE: &str = "nsfw, nude, naked, nudity, topless, explicit, sexual";

fn words(text: &str) -> String {
    let spaced: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", spaced.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn has(text: &str, list: &[&str]) -> bool {
    list.iter().any(|w| text.contains(&format!(" {w} ")))
}

/// An age under 18 written out, such as "12 year old" or "15yo".
fn young_age(text: &str) -> bool {
    let w: Vec<&str> = text.split_whitespace().collect();
    w.iter().enumerate().any(|(i, word)| {
        let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
        let Ok(age) = digits.parse::<u32>() else { return false };
        let rest = &word[digits.len()..];
        let next = w.get(i + 1).copied().unwrap_or("");
        age < 18 && (rest == "yo" || matches!(next, "year" | "years" | "yo" | "yr" | "yrs") && (rest.is_empty()))
    })
}

/// Why a description can't be made, if it can't.
pub fn refuse(prompt: &str, safe_for_work: bool) -> Option<&'static str> {
    let text = words(prompt);
    let child = has(&text, CHILD) || young_age(&text);
    let sexual = has(&text, SEXUAL);
    if child && sexual {
        return Some("Fleece never makes sexual pictures involving anyone under 18.");
    }
    if safe_for_work && sexual {
        return Some("Safe for work is on, so this can't be made. You can change that under Settings.");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_what_it_must() {
        for p in ["nude child", "a 12 year old, naked", "sexy schoolgirl", "15yo in lingerie"] {
            assert!(refuse(p, false).is_some(), "{p}");
        }
        assert!(refuse("nude study of an adult woman", true).is_some());
        assert!(refuse("nude study of an adult woman", false).is_none());
        for p in ["a child flying a kite", "Essex countryside", "a 40 year old oak tree at dawn", "kidney beans"] {
            assert!(refuse(p, true).is_none(), "{p}");
        }
    }
}
