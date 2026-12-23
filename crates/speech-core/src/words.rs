//! How to say words the main word list doesn't have: the CMU Pronouncing Dictionary, then two
//! known words run together ("webhook"), then the usual sounds of the letters.

use std::io::Read;
use std::sync::OnceLock;

use misaki_rs::{Fallback, fallback::FallbackError};

/// "word SOUNDS" lines, sorted by word.
fn dictionary() -> &'static str {
    static WORDS: OnceLock<String> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut text = String::new();
        let _ = flate2::read::GzDecoder::new(&include_bytes!("../assets/cmudict.gz")[..]).read_to_string(&mut text);
        text
    })
}

fn look_up(word: &str) -> Option<&'static str> {
    let text = dictionary();
    let (mut low, mut high) = (0, text.len());
    while low < high {
        let mid = low + (high - low) / 2;
        let start = text[..mid].rfind('\n').map_or(0, |i| i + 1);
        let end = text[mid..].find('\n').map_or(text.len(), |i| mid + i);
        let (w, sounds) = text[start..end].split_once(' ')?;
        match w.cmp(word) {
            std::cmp::Ordering::Equal => return Some(sounds),
            std::cmp::Ordering::Less => low = end + 1,
            std::cmp::Ordering::Greater => high = start,
        }
    }
    None
}

/// The dictionary's sounds in the voice model's alphabet.
fn spell(sounds: &str, british: bool, second: bool) -> String {
    let list: Vec<&str> = sounds.split(' ').collect();
    let vowel = |s: &str| s.ends_with(|c: char| c.is_ascii_digit());
    let mut out = String::new();
    for (i, s) in list.iter().enumerate() {
        let (name, stress) = match s.chars().last() {
            Some(c) if c.is_ascii_digit() => (&s[..s.len() - 1], c),
            _ => (*s, ' '),
        };
        match stress {
            '1' => out.push(if second { 'ˌ' } else { 'ˈ' }),
            '2' => out.push('ˌ'),
            _ => {}
        }
        let next_vowel = list.get(i + 1).is_some_and(|n| vowel(n));
        let after_vowel = i > 0 && vowel(list[i - 1]);
        out.push_str(match (name, british) {
            ("AA", false) => "ɑ",
            ("AA", true) => if list.get(i + 1) == Some(&"R") { "ɑː" } else { "ɒ" },
            ("AE", false) => "æ",
            ("AE", true) => "a",
            ("AH", _) => if stress == '0' { "ə" } else { "ʌ" },
            ("AO", false) => "ɔ",
            ("AO", true) => "ɔː",
            ("AW", _) => "W",
            ("AY", _) => "I",
            ("CH", _) => "ʧ",
            ("DH", _) => "ð",
            ("EH", _) => "ɛ",
            ("ER", false) => if stress == '0' { "əɹ" } else { "ɜɹ" },
            ("ER", true) => match (stress == '0', next_vowel) {
                (true, true) => "əɹ",
                (true, false) => "ə",
                (false, true) => "ɜːɹ",
                (false, false) => "ɜː",
            },
            ("EY", _) => "A",
            ("G", _) => "ɡ",
            ("HH", _) => "h",
            ("IH", _) => "ɪ",
            ("IY", false) => "i",
            ("IY", true) => if stress == '0' { "i" } else { "iː" },
            ("JH", _) => "ʤ",
            ("NG", _) => "ŋ",
            ("OW", false) => "O",
            ("OW", true) => "Q",
            ("OY", _) => "Y",
            // British voices only sound an R before a vowel.
            ("R", true) if !next_vowel => "",
            ("R", _) => "ɹ",
            ("SH", _) => "ʃ",
            // The quick American T in "water".
            ("T", false) if after_vowel && next_vowel && list[i + 1].ends_with('0') => "T",
            ("TH", _) => "θ",
            ("UH", _) => "ʊ",
            ("UW", false) => "u",
            ("UW", true) => "uː",
            ("Y", _) => "j",
            ("ZH", _) => "ʒ",
            ("B", _) => "b",
            ("D", _) => "d",
            ("F", _) => "f",
            ("K", _) => "k",
            ("L", _) => "l",
            ("M", _) => "m",
            ("N", _) => "n",
            ("P", _) => "p",
            ("S", _) => "s",
            ("T", _) => "t",
            ("V", _) => "v",
            ("W", _) => "w",
            ("Z", _) => "z",
            _ => "",
        });
    }
    out
}

/// Two known words run together, as names of apps and sites often are.
fn two_words(word: &str) -> Option<(&'static str, &'static str)> {
    let cuts = (3..word.len().saturating_sub(2)).filter(|i| word.is_char_boundary(*i));
    cuts.filter_map(|i| Some((word[..i].len().abs_diff(word.len() - i), look_up(&word[..i])?, look_up(&word[i..])?))).min_by_key(|c| c.0).map(|c| (c.1, c.2))
}

/// The usual sounds of English letters, longest groups first.
const LETTERS: &[(&str, &str)] = &[
    ("tion", "SH AH0 N"), ("sion", "ZH AH0 N"), ("ture", "CH ER0"), ("ough", "AO1"), ("augh", "AO1"), ("eigh", "EY1"), ("tch", "CH"), ("sch", "SH"), ("igh", "AY1"), ("dge", "JH"),
    ("oor", "AO1 R"), ("ear", "IH1 R"), ("eer", "IH1 R"), ("air", "EH1 R"), ("are", "EH1 R"), ("ore", "AO1 R"), ("ire", "AY1 ER0"), ("ure", "Y UH1 R"),
    ("ch", "CH"), ("sh", "SH"), ("th", "TH"), ("ph", "F"), ("wh", "W"), ("ck", "K"), ("ng", "NG"), ("qu", "K W"), ("kn", "N"), ("wr", "R"), ("gh", "G"), ("rh", "R"),
    ("ai", "EY1"), ("ay", "EY1"), ("au", "AO1"), ("aw", "AO1"), ("ea", "IY1"), ("ee", "IY1"), ("ei", "EY1"), ("eu", "Y UW1"), ("ew", "UW1"), ("ey", "IY0"), ("ie", "IY1"), ("oa", "OW1"),
    ("oi", "OY1"), ("oo", "UW1"), ("ou", "AW1"), ("ow", "OW1"), ("oy", "OY1"), ("ue", "UW1"), ("ui", "UW1"), ("ar", "AA1 R"), ("er", "ER0"), ("ir", "ER1"), ("or", "AO1 R"), ("ur", "ER1"),
    ("bb", "B"), ("cc", "K"), ("dd", "D"), ("ff", "F"), ("gg", "G"), ("ll", "L"), ("mm", "M"), ("nn", "N"), ("pp", "P"), ("rr", "R"), ("ss", "S"), ("tt", "T"), ("zz", "Z"),
    ("b", "B"), ("d", "D"), ("f", "F"), ("h", "HH"), ("j", "JH"), ("k", "K"), ("l", "L"), ("m", "M"), ("n", "N"), ("p", "P"), ("q", "K"), ("r", "R"), ("s", "S"), ("t", "T"), ("v", "V"), ("w", "W"), ("x", "K S"), ("z", "Z"),
];

fn from_letters(word: &str) -> String {
    let c: Vec<char> = word.chars().collect();
    let is_vowel = |i: usize| c.get(i).is_some_and(|c| "aeiouy".contains(*c));
    let soft = |i: usize| c.get(i).is_some_and(|c| "eiy".contains(*c));
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < c.len() {
        let rest: String = c[i..].iter().collect();
        let last = i + 1 == c.len();
        // A vowel, one consonant and a final E: "make", "zine".
        let long = !is_vowel(i + 1) && i + 3 == c.len() && c[i + 2] == 'e';
        let open = last || (!is_vowel(i + 1) && is_vowel(i + 2) && i + 3 != c.len() && i < 2);
        if let Some((group, sounds)) = LETTERS.iter().find(|(g, _)| rest.starts_with(g)) {
            out.extend(sounds.split(' ').map(String::from));
            i += group.len();
            continue;
        }
        let sounds = match c[i] {
            'a' if last => "AH0",
            'a' => if long || open { "EY1" } else { "AE1" },
            'e' if last && out.len() > 1 => "",
            'e' => if long || open { "IY1" } else { "EH1" },
            'i' if last => "IY0",
            'i' => if long || open { "AY1" } else { "IH1" },
            'o' => if long || open { "OW1" } else { "AA1" },
            'u' => if long || open { "UW1" } else { "AH1" },
            'y' if i == 0 && is_vowel(1) => "Y",
            'y' if last => if c.iter().filter(|c| "aeiou".contains(**c)).count() == 0 { "AY1" } else { "IY0" },
            'y' => "IH1",
            'c' => if soft(i + 1) { "S" } else { "K" },
            'g' => if soft(i + 1) { "JH" } else { "G" },
            _ => "",
        };
        if !sounds.is_empty() {
            out.push(sounds.into());
        }
        i += 1;
    }
    // One syllable takes the weight, the rest are light.
    let mut first = true;
    for s in &mut out {
        if s.ends_with('1') {
            if !first {
                s.pop();
                s.push('2');
            }
            first = false;
        }
    }
    out.join(" ")
}

const NAMES: [&str; 26] = [
    "EY1", "B IY1", "S IY1", "D IY1", "IY1", "EH1 F", "JH IY1", "EY1 CH", "AY1", "JH EY1", "K EY1", "EH1 L", "EH1 M", "EH1 N", "OW1", "P IY1", "K Y UW1", "AA1 R", "EH1 S", "T IY1", "Y UW1", "V IY1",
    "D AH1 B AH0 L Y UW0", "EH1 K S", "W AY1", "Z IY1",
];

/// The sounds of a word, or nothing when it has no letters to say.
pub fn say(word: &str, british: bool) -> Option<String> {
    let plain: String = word
        .chars()
        .map(|c| match c {
            '’' | '‘' => '\'',
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            c => c,
        })
        .collect();
    let small: String = plain.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || *c == '\'').collect();
    let small = small.trim_matches('\'');
    if small.is_empty() || small.len() > 60 {
        return None;
    }
    if let Some(s) = look_up(small) {
        return Some(spell(s, british, false));
    }
    if let Some(base) = small.strip_suffix("'s") {
        let said = say(base, british)?;
        let end = match said.chars().last() {
            Some('s' | 'z' | 'ʃ' | 'ʒ' | 'ʧ' | 'ʤ') => "ᵻz",
            Some('p' | 't' | 'k' | 'f' | 'θ') => "s",
            _ => "z",
        };
        return Some(said + end);
    }
    let letters: String = small.chars().filter(|c| *c != '\'').collect();
    let capitals = plain.len() > 1 && plain.chars().all(|c| c.is_ascii_uppercase());
    if capitals && plain.len() <= 5 || !letters.contains(['a', 'e', 'i', 'o', 'u', 'y']) {
        return Some(letters.bytes().map(|b| spell(NAMES[(b - b'a') as usize], british, false)).collect());
    }
    if let Some((a, b)) = two_words(&letters) {
        return Some(spell(a, british, false) + &spell(b, british, true));
    }
    Some(spell(&from_letters(&letters), british, false)).filter(|s| !s.is_empty())
}

pub struct Unknown {
    pub british: bool,
}

impl Fallback for Unknown {
    fn phonemize(&self, word: &str) -> Result<String, FallbackError> {
        say(word, self.british).ok_or_else(|| FallbackError::NoPhonemes { word: word.into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_words_the_list_lacks() {
        assert_eq!(look_up("water"), Some("W AO1 T ER0"));
        assert!(look_up("a").is_some() && look_up("zzz").is_none());
        assert_eq!(say("water", false).unwrap(), "wˈɔTəɹ");
        assert_eq!(say("water", true).unwrap(), "wˈɔːtə");
        assert_eq!(say("webhook", false).unwrap(), "wˈɛbhˌʊk");
        assert_eq!(say("UNK", false).unwrap(), "jˈuˈɛnkˈA");
        assert_eq!(say("Zorin", false).unwrap(), "zˈɔɹˌɪn");
        assert!(say("…", false).is_none());
        // Whatever is typed, something sayable or nothing comes back.
        for w in ["Rżnięte", "'", "xqz", "Ærøskøbing", "e", "日本", &"ab".repeat(40)] {
            let _ = say(w, true);
        }
    }
}
