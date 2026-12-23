//! Asking about a whole folder. Its documents are read here, on this computer, and held in
//! memory only. For each question the parts that fit it best are found and sent to the model
//! along with their files' names. The files themselves are never changed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use crate::files;

/// More files than this and the rest are left out, which the message box says.
const MOST_FILES: usize = 3000;
/// Letters taken from one file, and from all of them.
const MOST_IN_FILE: usize = 2_000_000;
const MOST_IN_ALL: usize = 80_000_000;
/// About how long one part is, in bytes.
const PART: usize = 1200;
/// How much is sent with a question, in bytes: around 3,500 words.
pub const SENT: usize = 20_000;
/// How many parts of one file are taken before others get a say.
const FROM_ONE: usize = 3;

struct Part {
    text: String,
    /// Each word in it, and how often.
    words: HashMap<String, u16>,
    length: f32,
}

struct Doc {
    /// Its place inside the folder.
    name: String,
    size: u64,
    changed: Option<SystemTime>,
    parts: Vec<Part>,
    /// The words of its name.
    named: HashSet<String>,
}

#[derive(Default)]
struct Docs {
    list: Vec<Doc>,
    /// Too many files, or too much in them, to take it all in.
    cut: bool,
}

/// A folder picked for a chat.
pub struct Folder {
    pub root: PathBuf,
    docs: Mutex<Docs>,
    /// Files read so far, and how many there are.
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    /// How many could be read, once they all were.
    pub read: AtomicUsize,
    pub ready: AtomicBool,
    pub cut: AtomicBool,
    /// It was let go; stop reading.
    pub stop: AtomicBool,
}

/// What is sent with a question.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub text: String,
    /// The files the parts came from.
    pub files: Vec<String>,
}

impl Folder {
    pub fn new(root: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            root,
            docs: Mutex::default(),
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            ready: AtomicBool::new(false),
            cut: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        })
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(|| self.root.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    /// Waits for whoever is reading it, unless stopped.
    fn hold(&self, stop: &AtomicBool) -> Option<MutexGuard<'_, Docs>> {
        loop {
            if stop.load(Ordering::Relaxed) || self.stop.load(Ordering::Relaxed) {
                return None;
            }
            match self.docs.try_lock() {
                Ok(d) => return Some(d),
                Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    /// Reads the files that are new or changed since the last time. Gives back false when stopped.
    pub fn refresh(&self, stop: &AtomicBool) -> Result<bool, String> {
        let Some(mut docs) = self.hold(stop) else { return Ok(false) };
        std::fs::read_dir(&self.root).map_err(|_| format!("The folder {} can't be opened. It may have been moved.", self.name()))?;
        let mut found = vec![];
        let mut cut = walk(&self.root, &self.root, &mut found);
        let mut old: HashMap<String, Doc> = docs.list.drain(..).map(|d| (d.name.clone(), d)).collect();
        let mut keep = vec![];
        let mut fresh = vec![];
        for (name, size, changed) in found {
            match old.remove(&name) {
                Some(d) if d.size == size && d.changed == changed => keep.push(d),
                _ => fresh.push((name, size, changed)),
            }
        }
        drop(old);
        self.done.store(0, Ordering::Relaxed);
        self.total.store(fresh.len(), Ordering::Relaxed);
        self.ready.store(fresh.is_empty(), Ordering::Relaxed);
        // A few at a time: PDFs are slow to read.
        let next = AtomicUsize::new(0);
        let letters = AtomicUsize::new(keep.iter().flat_map(|d| &d.parts).map(|p| p.text.len()).sum());
        let too_much = AtomicBool::new(false);
        let read = Mutex::new(vec![]);
        let stopped = || stop.load(Ordering::Relaxed) || self.stop.load(Ordering::Relaxed);
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4) {
                s.spawn(|| {
                    while !stopped()
                        && let Some((name, size, changed)) = fresh.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        let mut text = files::text(&self.root.join(name)).unwrap_or_default();
                        if text.len() > MOST_IN_FILE {
                            text.truncate(text.floor_char_boundary(MOST_IN_FILE));
                            too_much.store(true, Ordering::Relaxed);
                        }
                        if letters.fetch_add(text.len(), Ordering::Relaxed) + text.len() > MOST_IN_ALL {
                            letters.fetch_sub(text.len(), Ordering::Relaxed);
                            text.clear();
                            too_much.store(true, Ordering::Relaxed);
                        }
                        let doc = Doc { named: words(name).into_iter().collect(), name: name.clone(), size: *size, changed: *changed, parts: split(&text).into_iter().map(part).collect() };
                        read.lock().unwrap().push(doc);
                        self.done.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
        });
        keep.extend(read.into_inner().unwrap());
        keep.sort_by(|a, b| a.name.cmp(&b.name));
        docs.list = keep;
        cut |= too_much.load(Ordering::Relaxed);
        docs.cut |= cut;
        self.cut.store(docs.cut, Ordering::Relaxed);
        self.read.store(docs.list.iter().filter(|d| !d.parts.is_empty()).count(), Ordering::Relaxed);
        // When stopped, the files left out are read before the next question.
        self.ready.store(true, Ordering::Relaxed);
        Ok(!stopped())
    }

    /// The parts that fit the question best, or how the files begin when nothing does.
    /// `before` is the last thing asked: "and the second one?" only makes sense with it.
    pub fn find(&self, question: &str, before: &str, stop: &AtomicBool) -> Option<Found> {
        let docs = self.hold(stop)?;
        let with_text: Vec<&Doc> = docs.list.iter().filter(|d| !d.parts.is_empty()).collect();
        let mut asked: HashMap<String, f32> = words(before).into_iter().map(|w| (w, 0.3)).collect();
        asked.extend(words(question).into_iter().map(|w| (w, 1.0)));
        let count = with_text.iter().map(|d| d.parts.len()).sum::<usize>().max(1) as f32;
        let usual = with_text.iter().flat_map(|d| &d.parts).map(|p| p.length).sum::<f32>() / count;
        // Words found in few parts say the most.
        let rare: HashMap<&str, f32> = asked
            .keys()
            .map(|w| {
                let n = with_text.iter().flat_map(|d| &d.parts).filter(|p| p.words.contains_key(w)).count() as f32;
                (w.as_str(), (1.0 + (count - n + 0.5) / (n + 0.5)).ln())
            })
            .collect();
        let mut scored: Vec<(f32, usize, usize)> = vec![];
        for (d, doc) in with_text.iter().enumerate() {
            let name: f32 = asked.iter().filter(|(w, _)| doc.named.contains(*w)).map(|(_, v)| v * 2.0).sum();
            for (i, p) in doc.parts.iter().enumerate() {
                let mut score = name;
                for (w, value) in &asked {
                    if let Some(n) = p.words.get(w) {
                        let n = *n as f32;
                        score += value * rare[w.as_str()] * n * 2.2 / (n + 1.2 * (0.25 + 0.75 * p.length / usual));
                    }
                }
                if score > 0.0 {
                    scored.push((score, d, i));
                }
            }
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        if scored.is_empty() {
            scored = (0..with_text.len()).map(|d| (0.0, d, 0)).collect();
        }
        let (mut picked, mut size) = (vec![], 0);
        let mut each: HashMap<usize, usize> = HashMap::new();
        // Second time round, whatever room is left goes to the best of the rest.
        for most in [FROM_ONE, usize::MAX] {
            for &(_, d, i) in &scored {
                let from = each.entry(d).or_default();
                let length = with_text[d].parts[i].text.len();
                if *from >= most || size + length > SENT || picked.contains(&(d, i)) {
                    continue;
                }
                *from += 1;
                size += length;
                picked.push((d, i));
            }
        }
        // The best file first; inside a file, in reading order.
        let mut order: Vec<usize> = vec![];
        for (d, _) in &picked {
            if !order.contains(d) {
                order.push(*d);
            }
        }
        let mut text = format!("The user picked a folder named \"{}\". These parts of its files may help with the question. Answer from them, and name the file each fact comes from. If the answer isn't in them, say so; don't guess.\n\n", self.name());
        let names: Vec<&str> = with_text.iter().take(80).map(|d| d.name.as_str()).collect();
        let more = with_text.len() - names.len();
        text.push_str(&format!("Files in the folder: {}{}\n\n", names.join(", "), if more > 0 { format!(", and {more} more") } else { String::new() }));
        for d in &order {
            let mut parts: Vec<usize> = picked.iter().filter(|p| p.0 == *d).map(|p| p.1).collect();
            parts.sort_unstable();
            let body: Vec<&str> = parts.iter().map(|i| with_text[*d].parts[*i].text.as_str()).collect();
            text.push_str(&format!("From the file \"{}\":\n<file>\n{}\n</file>\n\n", with_text[*d].name, body.join("\n…\n")));
        }
        text.push_str("The question: ");
        Some(Found { text, files: order.into_iter().map(|d| with_text[d].name.clone()).collect() })
    }
}

type Listed = (String, u64, Option<SystemTime>);

/// Every document in a folder and the folders inside it. Links are not followed. True when
/// there were too many.
fn walk(root: &Path, dir: &Path, out: &mut Vec<Listed>) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else { return false };
    let mut dirs = vec![];
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // "~$" files are what Word leaves while a document is open.
        if name.starts_with('.') || name.starts_with("~$") || name == "node_modules" || name == "target" {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            dirs.push(entry.path());
            continue;
        }
        let path = entry.path();
        let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if !kind.is_file() || !files::DOCUMENTS.contains(&ending.as_str()) {
            continue;
        }
        if out.len() >= MOST_FILES {
            return true;
        }
        if let (Ok(about), Ok(inside)) = (entry.metadata(), path.strip_prefix(root)) {
            out.push((inside.to_string_lossy().into_owned(), about.len(), about.modified().ok()));
        }
    }
    dirs.sort();
    dirs.iter().any(|d| walk(root, d, out))
}

/// Cuts a text into parts of about [`PART`] bytes, between paragraphs or lines where it can.
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut now = String::new();
    let mut close = |now: &mut String| {
        if !now.trim().is_empty() {
            out.push(now.trim().to_string());
        }
        now.clear();
    };
    for line in text.lines() {
        // An empty line is a good place to stop once there is enough.
        if line.trim().is_empty() && now.len() > PART * 2 / 3 || now.len() + line.len() > PART * 3 / 2 && now.len() > PART / 3 {
            close(&mut now);
        }
        let mut line = line.trim_end();
        // A whole page can be one line.
        while now.len() + line.len() > PART * 3 / 2 {
            let most = line.floor_char_boundary(PART.saturating_sub(now.len()).max(200));
            let at = line[..most].rfind([' ', '.', '。']).map_or(most, |i| line.ceil_char_boundary(i + 1));
            now.push_str(&line[..at]);
            close(&mut now);
            line = &line[at..];
        }
        now.push_str(line);
        now.push('\n');
    }
    close(&mut now);
    out
}

fn part(text: String) -> Part {
    let mut count: HashMap<String, u16> = HashMap::new();
    let mut length = 0.0;
    for w in words(&text) {
        length += 1.0;
        let n = count.entry(w).or_default();
        *n = n.saturating_add(1);
    }
    Part { text, words: count, length }
}

/// Words that say nothing about what is being asked.
const EMPTY: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "how", "i", "if", "in", "into", "is", "it", "its", "me", "my", "of", "on",
    "or", "our", "please", "say", "says", "should", "so", "tell", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this", "to", "was", "we", "were", "what", "when", "where", "which",
    "who", "why", "will", "with", "would", "you", "your", "about", "file", "files", "folder",
];

/// The words of a text, small and without their endings, so that "invoices" finds "invoice".
fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        // Some scripts put no spaces between words: take their letters in pairs.
        if word.chars().any(|c| ('\u{2e80}'..'\u{fb00}').contains(&c)) {
            let letters: Vec<char> = word.chars().collect();
            out.extend(letters.windows(2.min(letters.len())).map(|p| p.iter().collect::<String>()));
            continue;
        }
        let word = word.to_lowercase();
        if !EMPTY.contains(&word.as_str()) {
            out.push(stem(word));
        }
    }
    out
}

fn stem(mut word: String) -> String {
    if !word.is_ascii() || word.len() < 4 || word.bytes().any(|b| b.is_ascii_digit()) {
        return word;
    }
    if word.ends_with("ies") {
        word.truncate(word.len() - 3);
        word.push('y');
    } else if let Some(end) = ["ing", "ed", "es", "s"].into_iter().find(|e| word.ends_with(e) && word.len() - e.len() >= 3)
        && !word.ends_with("ss")
    {
        word.truncate(word.len() - end.len());
        // "planned", "running"
        let b = word.as_bytes();
        if end.len() > 1 && b.len() > 3 && b[b.len() - 1] == b[b.len() - 2] && !matches!(b[b.len() - 1], b'l' | b's') {
            word.pop();
        }
    }
    if word.len() > 3 && word.ends_with('e') {
        word.pop();
    }
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_right_files_and_sees_changes() {
        let dir = std::env::temp_dir().join(format!("fleece-folder-{}", crate::new_id())).join("Papers");
        std::fs::create_dir_all(dir.join("house/.private")).unwrap();
        let put = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        put("lease.txt", "The monthly rent is 900 dollars, due on the first.\n\nPets are allowed with a deposit of 200 dollars.");
        put("house/boiler.md", "Serviced in March 2025. The next inspection is planned for April 2026.");
        put("recipe.txt", "Simmer the lentils for thirty minutes with cumin.");
        put("house/.private/secret.txt", "rent rent rent");
        put("photo.png", "rent");
        put("empty.txt", " ");
        let (f, no) = (Folder::new(dir.clone()), AtomicBool::new(false));
        assert_eq!(f.refresh(&no), Ok(true));
        assert_eq!((f.read.load(Ordering::Relaxed), f.name().as_str()), (3, "Papers"));
        let ask = |q: &str, b: &str| f.find(q, b, &no).unwrap();
        let rent = ask("How much is the rent?", "");
        assert_eq!(rent.files, ["lease.txt"]);
        assert!(rent.text.contains("900 dollars") && rent.text.contains("house/boiler.md") && !rent.text.contains("secret"));
        assert_eq!(ask("When are inspections of the boiler?", "").files[0], dir.join("house/boiler.md").strip_prefix(&dir).unwrap().to_string_lossy());
        assert_eq!(ask("And when is it due?", "Which pets are allowed?").files, ["lease.txt"]);
        assert_eq!(ask("What is this?", "").files.len(), 3, "nothing fits: how they all begin");

        put("lease.txt", "The monthly rent went up to 1050 dollars.");
        std::fs::remove_file(dir.join("recipe.txt")).unwrap();
        assert_eq!(f.refresh(&no), Ok(true));
        assert_eq!((f.total.load(Ordering::Relaxed), f.read.load(Ordering::Relaxed)), (1, 2), "only the changed file is read again");
        assert!(ask("rent", "").text.contains("1050"));

        f.stop.store(true, Ordering::Relaxed);
        assert!(f.refresh(&no) == Ok(false) && f.find("rent", "", &no).is_none());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        assert!(Folder::new(dir).refresh(&no).unwrap_err().contains("can't be opened"));
    }

    #[test]
    fn parts_keep_every_word_and_stay_small() {
        let text = format!("{}\n\n{}\n{}", "One two three. ".repeat(500), "短い文。".repeat(700), "short line\n".repeat(400));
        let parts = split(&text);
        assert!(parts.iter().all(|p| p.len() <= PART * 2), "{:?}", parts.iter().map(String::len).max());
        let bare = |s: &str| s.split_whitespace().collect::<String>();
        assert_eq!(bare(&parts.concat()), bare(&text));
        for (a, b) in [("invoices", "invoice"), ("planned", "planning"), ("policies", "policy"), ("running", "run"), ("tax", "taxes")] {
            assert_eq!(stem(a.into()), stem(b.into()));
        }
    }

    #[test]
    fn never_sends_too_much() {
        let dir = std::env::temp_dir().join(format!("fleece-folder-{}", crate::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..40 {
            std::fs::write(dir.join(format!("{i:02}.txt")), "The budget was agreed by everyone at the meeting.\n".repeat(400)).unwrap();
        }
        let (f, no) = (Folder::new(dir.clone()), AtomicBool::new(false));
        f.refresh(&no).unwrap();
        let found = f.find("budget", "", &no).unwrap();
        assert!(found.text.len() < SENT + 3000 && found.files.len() > 2, "{} {}", found.text.len(), found.files.len());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
