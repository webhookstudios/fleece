//! A batch: a list of pictures to make, how it is written by an AI, imported from a file,
//! and saved with a catalog when asked. It is held in memory only.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::ask;

pub const MOST: usize = 500;
/// How many descriptions are asked for at a time; small models repeat themselves past this.
const AT_ONCE: usize = 10;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Waiting,
    Done,
    Failed(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub title: String,
    /// Subject and scene only; the batch's style is added when making.
    pub prompt: String,
    pub status: Status,
    /// The made picture, as PNG bytes.
    #[serde(skip)]
    pub picture: Option<Arc<Vec<u8>>>,
    /// Where it was saved, if it was.
    pub saved: Option<PathBuf>,
    pub seed: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Batch {
    pub brief: String,
    pub items: Vec<Item>,
}

impl Batch {
    pub fn count(&self, status: fn(&Status) -> bool) -> usize {
        self.items.iter().filter(|i| status(&i.status)).count()
    }

    /// Pictures made and not saved yet: they are lost if the app closes.
    pub fn unsaved(&self) -> usize {
        self.items.iter().filter(|i| i.picture.is_some() && i.saved.is_none()).count()
    }

    /// Saves every made picture into `folder`. The descriptions are only written, to a
    /// catalog.csv, when `catalog` is on. Returns how many.
    pub fn save_all(&mut self, folder: &Path, style: &str, catalog: bool) -> std::io::Result<usize> {
        let mut out = String::from("number,title,description,style,seed,file\n");
        let mut count = 0;
        for (i, item) in self.items.iter_mut().enumerate() {
            let Some(picture) = item.picture.clone() else { continue };
            let file = crate::store::save_new(folder, &file_name(i + 1, &item.title), &picture)?;
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let row = [(i + 1).to_string(), item.title.clone(), item.prompt.clone(), style.to_string(), item.seed.to_string(), name];
            out.push_str(&row.map(|f| csv_field(&f)).join(","));
            out.push('\n');
            item.saved = Some(file);
            count += 1;
        }
        if catalog && count > 0 {
            crate::store::save_new(folder, "catalog.csv", out.as_bytes())?;
        }
        Ok(count)
    }
}

fn csv_field(text: &str) -> String {
    // A leading =, +, - or @ would run as a formula in a spreadsheet.
    let text = if text.starts_with(['=', '+', '-', '@']) { format!("'{text}") } else { text.to_string() };
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

/// A title made safe for a file name on every system.
pub fn file_name(number: usize, title: &str) -> String {
    let clean: String = title.chars().map(|c| if c.is_alphanumeric() || " -_'".contains(c) { c } else { ' ' }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect::<String>();
    format!("{number:03} {}", clean.trim()).trim().to_string() + ".png"
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let (mut row, mut field, mut quoted) = (vec![], String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\r' if !quoted => {}
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn short_title(prompt: &str) -> String {
    prompt.split([',', '.']).next().unwrap_or("").split_whitespace().take(7).collect::<Vec<_>>().join(" ")
}

fn item(title: &str, prompt: &str) -> Option<Item> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return None;
    }
    let title = if title.trim().is_empty() { short_title(prompt) } else { title.trim().to_string() };
    Some(Item { title, prompt: prompt.to_string(), ..Default::default() })
}

/// A CSV with a column named prompt, description or subject (and maybe title), or else plain
/// text with one description per line.
pub fn import(text: &str, is_csv: bool) -> Vec<Item> {
    let text = text.trim_start_matches('\u{feff}');
    if is_csv {
        let rows = csv_rows(text);
        let head: Vec<String> = rows.first().into_iter().flatten().map(|h| h.trim().to_lowercase()).collect();
        if let Some(p) = ["prompt", "description", "subject"].iter().find_map(|n| head.iter().position(|h| h == n)) {
            let t = head.iter().position(|h| h == "title");
            return rows.iter().skip(1).filter_map(|r| item(t.and_then(|t| r.get(t)).map_or("", String::as_str), r.get(p)?)).take(MOST).collect();
        }
        return rows.iter().filter_map(|r| item("", r.first()?)).take(MOST).collect();
    }
    text.lines().filter(|l| !l.trim_start().starts_with('#')).filter_map(|l| item("", l)).take(MOST).collect()
}

/// The first number in a request such as "make 50 stock photos".
pub fn count_in(brief: &str) -> Option<usize> {
    brief.split(|c: char| !c.is_alphanumeric()).find_map(|w| w.parse::<usize>().ok()).filter(|n| (2..=MOST).contains(n))
}

const WRITER: &str = "You write descriptions for an image generator. For each picture give a \
short title and a description of 15 to 35 words naming the subject, what is happening, the setting, the framing and the \
light. Describe only what is seen. Do not mention style, camera, quality or resolution words; those are added later. No \
real people's names, brand names, logos or written text in the picture. No sexual content, gore or hate. Every picture \
must differ clearly in subject and setting from the others.";

fn item_schema() -> Value {
    json!({"type": "object", "properties": {"title": {"type": "string"}, "description": {"type": "string"}}, "required": ["title", "description"], "additionalProperties": false})
}

fn items_in(v: &Value) -> Vec<Item> {
    v.as_array().into_iter().flatten().filter_map(|i| item(i["title"].as_str().unwrap_or(""), i["description"].as_str().unwrap_or(""))).collect()
}

fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    norm(a) == norm(b)
}

/// Whether two descriptions are of the same picture: most of their longer words are shared.
fn alike(a: &str, b: &str) -> bool {
    let words = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 3).map(String::from).collect::<std::collections::HashSet<_>>();
    let (a, b) = (words(a), words(b));
    a.intersection(&b).count() * 10 > a.len().min(b.len()) * 6
}

/// Writes `count` new descriptions, a few at a time. `found` gets each lot as it arrives and
/// returns false to stop. `have` are titles already in the list.
pub fn write(model: &str, brief: &str, count: usize, mut have: Vec<String>, mut found: impl FnMut(Vec<Item>) -> bool) -> Result<(), String> {
    let schema = json!({"type": "object", "properties": {"pictures": {"type": "array", "items": item_schema()}}, "required": ["pictures"], "additionalProperties": false});
    let mut left = count.min(MOST);
    let mut empty = 0;
    let mut seen: Vec<String> = vec![];
    let mut again = String::new();
    while left > 0 {
        let n = left.min(AT_ONCE);
        let covered = have.iter().rev().take(150).cloned().collect::<Vec<_>>().join("; ");
        let user = format!(
            "The request: {brief}\nWrite exactly {n} pictures for it. Keep to any mix of subjects the request asks for across the whole set of {total}.{already}",
            total = have.len() + left,
            already = if covered.is_empty() { String::new() } else { format!("\nAlready written, so choose different subjects: {covered}") },
        ) + &again;
        let answer = ask(model, WRITER, &user, &schema)?;
        let mut fresh: Vec<Item> = vec![];
        let mut repeated = vec![];
        for mut i in items_in(&answer["pictures"]) {
            if fresh.len() >= n {
                break;
            }
            if have.iter().any(|t| same(t, &i.title)) {
                // Small models reuse a title for a new picture. After a try without anything new, that will do.
                if empty == 0 || seen.iter().any(|p| alike(p, &i.prompt)) {
                    repeated.push(i.title);
                    continue;
                }
                i.title = (2..).map(|k| format!("{} {k}", i.title)).find(|t| !have.iter().any(|h| same(h, t))).unwrap_or_default();
            }
            have.push(i.title.clone());
            seen.push(i.prompt.clone());
            fresh.push(i);
        }
        if fresh.is_empty() {
            empty += 1;
            again = format!("\nYou wrote these again: {}. Write about something else this time, with a new title.", repeated.join("; "));
            if empty == 3 {
                return Err("The AI kept repeating itself. Try a broader request or a larger model.".into());
            }
            continue;
        }
        again.clear();
        empty = 0;
        left -= fresh.len().min(left);
        if !found(fresh) {
            break;
        }
    }
    Ok(())
}

/// A change to the list asked for in chat.
#[derive(Debug, Default)]
pub struct Changes {
    pub reply: String,
    /// (index, new title and description)
    pub replace: Vec<(usize, Item)>,
    pub remove: Vec<usize>,
    /// How many new pictures to write, and about what.
    pub add: usize,
    pub add_about: String,
}

pub fn chat(model: &str, batch: &Batch, message: &str) -> Result<Changes, String> {
    let system = "You help edit a numbered list of pictures to be generated. Change only what the user asks. To \
change existing pictures, put each in `replace` with its number and a full new title and description (15 to 35 words, \
only what is seen, no style or camera words). To drop pictures, list their numbers in `remove`. To have new ones \
written, set `add` to how many and `add_about` to what they should show; otherwise 0 and empty. Swapping some pictures \
for another kind (such as more outdoor, fewer people) is done with `replace`, keeping the total the same. Say what you \
did in `reply`, in one short sentence. No sexual content, gore or hate.";
    let schema = json!({"type": "object", "properties": {
        "reply": {"type": "string"},
        "replace": {"type": "array", "items": {"type": "object", "properties": {"number": {"type": "integer"}, "title": {"type": "string"}, "description": {"type": "string"}}, "required": ["number", "title", "description"], "additionalProperties": false}},
        "remove": {"type": "array", "items": {"type": "integer"}},
        "add": {"type": "integer"},
        "add_about": {"type": "string"}
    }, "required": ["reply", "replace", "remove", "add", "add_about"], "additionalProperties": false});
    // Long lists are shown by title only, to fit a small model.
    let long = batch.items.len() > 60;
    let list: String = batch.items.iter().enumerate().map(|(i, it)| format!("{}. {}{}\n", i + 1, it.title, if long { String::new() } else { format!(": {}", it.prompt) })).collect();
    let user = format!("The request the list was written for: {}\nThe list:\n{list}\nThe user says: {message}", batch.brief);
    let v = ask(model, system, &user, &schema)?;
    Ok(changes(&v, batch.items.len()))
}

fn changes(v: &Value, len: usize) -> Changes {
    let index = |n: &Value| n.as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|i| *i < len);
    let mut remove: Vec<usize> = v["remove"].as_array().into_iter().flatten().filter_map(index).collect();
    remove.sort_unstable();
    remove.dedup();
    Changes {
        reply: v["reply"].as_str().unwrap_or("").to_string(),
        replace: v["replace"].as_array().into_iter().flatten().filter_map(|r| Some((index(&r["number"])?, item(r["title"].as_str().unwrap_or(""), r["description"].as_str().unwrap_or(""))?))).collect(),
        remove,
        add: (v["add"].as_u64().unwrap_or(0) as usize).min(MOST.saturating_sub(len)),
        add_about: v["add_about"].as_str().unwrap_or("").to_string(),
    }
}

impl Changes {
    /// Pictures already made are never changed or dropped.
    pub fn apply(&self, batch: &mut Batch) -> usize {
        let mut changed = 0;
        for (i, new) in &self.replace {
            if let Some(old) = batch.items.get_mut(*i)
                && old.status != Status::Done
            {
                // Its picture, if any, stays until a new one is made.
                *old = Item { picture: old.picture.take(), saved: old.saved.take(), ..new.clone() };
                changed += 1;
            }
        }
        for &i in self.remove.iter().rev() {
            if batch.items.get(i).is_some_and(|it| it.status != Status::Done) {
                batch.items.remove(i);
                changed += 1;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_and_exports() {
        let csv = import("id,title,subject\n1,\"A, b\",\"a \"\"red\"\" kite\"\n2,,two dogs, running\n", true);
        assert_eq!((csv[0].title.as_str(), csv[0].prompt.as_str()), ("A, b", "a \"red\" kite"));
        assert_eq!(csv[1].title, "two dogs");
        assert_eq!(import("# note\none cat\n\n two cats \n", false).len(), 2);
        assert_eq!(csv_field("=1+1"), "'=1+1");
        assert_eq!(file_name(7, "A/B: \"kite\""), "007 A B kite.png");
        assert_eq!(count_in("make 50 stock photos"), Some(50));
        assert_eq!(count_in("stock photos"), None);
    }

    #[test]
    fn the_same_picture_in_other_words() {
        let a = "Ripe red strawberries on a rustic wooden table with scattered green leaves in soft sunlight";
        assert!(alike(a, "Red ripe strawberries sit on a wooden rustic table, green leaves scattered around in sunlight"));
        assert!(!alike(a, "A bowl of yellow lemons beside a blue linen napkin on a marble counter at noon"));
    }

    #[test]
    fn descriptions_are_only_saved_when_asked() {
        let mut b = Batch { items: import("a red kite", false), ..Default::default() };
        b.items[0].picture = Some(b"png".to_vec().into());
        for catalog in [false, true] {
            let dir = std::env::temp_dir().join(format!("fleece-batch-{}", crate::random_u64()));
            assert_eq!(b.save_all(&dir, "soft light", catalog).unwrap(), 1);
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1 + catalog as usize);
            assert_eq!(dir.join("catalog.csv").exists(), catalog);
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn chat_changes_skip_bad_numbers_and_made_pictures() {
        let mut b = Batch { items: import("a\nb\nc", false), ..Default::default() };
        b.items[0].status = Status::Done;
        let c = changes(&json!({"reply": "ok", "replace": [{"number": 2, "title": "B", "description": "new b"}, {"number": 9, "title": "x", "description": "x"}], "remove": [1, 3, 3, 0], "add": 2, "add_about": "d"}), 3);
        assert_eq!(c.apply(&mut b), 2);
        assert_eq!(b.items.iter().map(|i| i.prompt.as_str()).collect::<Vec<_>>(), ["a", "new b"]);
    }
}
