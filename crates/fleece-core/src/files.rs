//! Files and pictures sent along with a chat message. They are read here, on this computer,
//! and go only to the model.

use std::io::Read;
use std::path::Path;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Attached {
    pub name: String,
    /// What a file says. Saved with the chat.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// A picture, as a base64 JPEG. Never written to disk: a saved chat has only its name.
    #[serde(default, skip_serializing)]
    pub picture: String,
    /// Only the first part of the file fits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

impl Attached {
    pub fn is_picture(&self) -> bool {
        !self.picture.is_empty()
    }

    /// Only the name is left: a picture, and Fleece was closed since. It never keeps those.
    pub fn is_gone(&self) -> bool {
        self.text.is_empty() && self.picture.is_empty()
    }
}

const MOST_BYTES: u64 = 50 << 20;
/// About 25,000 words, which is all most models can take in at home.
pub const MOST_TEXT: usize = 100_000;
/// Pictures are made smaller than this: models look at them smaller still.
const SIDE: u32 = 1344;

pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp"];
/// For the file picker; any other file holding plain text works too.
pub const DOCUMENTS: &[&str] = &["pdf", "docx", "txt", "md", "csv", "json", "html", "xml", "yaml", "toml", "log", "py", "js", "ts", "rs", "c", "cpp", "h", "java", "go", "sh", "css", "sql"];

/// Reads a file or picture to send with a message.
pub fn read(path: &Path) -> Result<Attached, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let about = std::fs::metadata(path).map_err(|_| format!("{name} can't be opened."))?;
    if about.is_dir() {
        return Err(format!("{name} is a folder. Add the files inside it instead."));
    }
    if about.len() > MOST_BYTES {
        return Err(format!("{name} is too large. Files can be up to 50 MB."));
    }
    if PICTURES.contains(&kind.as_str()) {
        let bytes = std::fs::read(path).map_err(|_| format!("{name} can't be opened."))?;
        return Ok(Attached { picture: picture(&bytes).ok_or_else(|| format!("{name} isn't a picture Fleece can open."))?, name, ..Default::default() });
    }
    let text = text(path)?;
    let cut = text.char_indices().nth(MOST_TEXT).map(|(i, _)| i);
    Ok(Attached { text: text[..cut.unwrap_or(text.len())].into(), cut: cut.is_some(), name, ..Default::default() })
}

/// Everything a document says.
pub fn text(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MOST_BYTES) {
        return Err(format!("{name} is too large. Files can be up to 50 MB."));
    }
    let bytes = std::fs::read(path).map_err(|_| format!("{name} can't be opened."))?;
    let text = match kind.as_str() {
        "pdf" => pdf(&bytes).ok_or_else(|| format!("{name} can't be read. It may be damaged or need a password."))?,
        "docx" => docx(&bytes).ok_or_else(|| format!("{name} can't be read. It may be damaged or need a password."))?,
        _ => plain(bytes).ok_or_else(|| format!("Fleece can't read {name}. It opens pictures, PDFs, Word documents (.docx) and plain text."))?,
    };
    let text = text.trim();
    if text.is_empty() {
        let why = if kind == "pdf" { " It may be a scan, which is a picture of a page." } else { "" };
        return Err(format!("There is no text in {name}.{why}"));
    }
    Ok(text.into())
}

fn picture(bytes: &[u8]) -> Option<String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1 << 30);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = image::ImageDecoder::orientation(&mut decoder).unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(turn); // phone photos are often stored sideways
    if img.width().max(img.height()) > SIDE {
        img = img.resize(SIDE, SIDE, image::imageops::FilterType::Lanczos3);
    }
    // See-through parts become white rather than black. Writing it afresh also leaves out
    // whatever the photo carried, such as where it was taken.
    let mut flat = image::RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut flat, &img.to_rgba8(), 0, 0);
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode_image(&image::DynamicImage::ImageRgba8(flat).to_rgb8()).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(out))
}

fn plain(bytes: Vec<u8>) -> Option<String> {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.as_chunks::<2>().0.iter().map(|c| f(*c)).collect::<Vec<_>>());
    match bytes.as_slice() {
        [0xff, 0xfe, rest @ ..] => return Some(wide(rest, u16::from_le_bytes)),
        [0xfe, 0xff, rest @ ..] => return Some(wide(rest, u16::from_be_bytes)),
        b if b.contains(&0) => return None, // not text
        _ => {}
    }
    Some(match String::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        // Older Windows files: every byte is a letter.
        Err(e) => e.into_bytes().iter().map(|b| *b as char).collect(),
    })
}

fn pdf(bytes: &[u8]) -> Option<String> {
    // Odd PDFs can trip the reader; that must not end Fleece.
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes).ok()).ok().flatten()
}

/// The words of a Word document: a zip with the text in one XML file.
fn docx(bytes: &[u8]) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut xml = String::new();
    zip.by_name("word/document.xml").ok()?.take(64 << 20).read_to_string(&mut xml).ok()?;
    let (mut out, mut in_text) = (String::new(), false);
    let mut rest = xml.as_str();
    while let Some(i) = rest.find('<') {
        if in_text {
            out.push_str(&unescape(&rest[..i]));
        }
        let end = i + rest[i..].find('>')?;
        let tag = &rest[i + 1..end];
        let name = tag.split([' ', '/']).find(|s| !s.is_empty()).unwrap_or("");
        let (closing, empty) = (tag.starts_with('/'), tag.ends_with('/'));
        match name {
            "w:t" => in_text = !closing && !empty,
            "w:p" if closing => out.push('\n'),
            // One with a value only sets where tabs stop.
            "w:tab" if !closing && !tag.contains("w:val") => out.push('\t'),
            "w:br" => out.push('\n'),
            // A table's cells share a line, one line to a row.
            "w:tc" if closing => {
                out.truncate(out.trim_end_matches('\n').len());
                out.push('\t');
            }
            "w:tr" if closing => {
                out.truncate(out.trim_end_matches('\t').len());
                out.push('\n');
            }
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    Some(out)
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// A message's words with its files' text, as the model gets it.
pub fn with_files(content: &str, files: &[Attached]) -> String {
    let mut out = String::new();
    for f in files.iter().filter(|f| !f.is_picture()) {
        if f.is_gone() {
            out.push_str(&format!("(The picture \"{}\" was shown here earlier and can't be seen any more.)\n\n", f.name));
            continue;
        }
        let cut = if f.cut { " (only the first part; the file is longer)" } else { "" };
        out.push_str(&format!("The file \"{}\"{cut}:\n<file>\n{}\n</file>\n\n", f.name, f.text));
    }
    out + content
}

/// The memory, in tokens, an answer needs for this much text: at least what Settings says,
/// and no more than a home computer can usually spare.
pub fn room(letters: usize, pictures: usize, set: u32) -> u32 {
    let need = letters / 3 + pictures * 1500 + 2048;
    set.max((need as u32).next_multiple_of(4096).min(40_960))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_text_documents_and_pictures() {
        let dir = std::env::temp_dir().join(format!("fleece-files-{}", crate::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, b: &[u8]| {
            std::fs::write(dir.join(name), b).unwrap();
            read(&dir.join(name))
        };
        assert_eq!(put("a.txt", b"hello ").unwrap().text, "hello");
        assert_eq!(put("old.txt", b"caf\xe9").unwrap().text, "café");
        assert_eq!(put("wide.txt", b"\xff\xfeh\0i\0").unwrap().text, "hi");
        assert!(put("x.bin", b"a\0b").unwrap_err().contains("can't read x.bin"));
        assert!(put("bad.pdf", b"%PDF-1.4 nonsense").is_err());
        assert!(put("empty.txt", b"  ").unwrap_err().contains("no text"));
        assert!(put("not.png", b"nope").is_err());
        assert!(read(&dir).unwrap_err().contains("folder"));
        let long = put("long.txt", "é".repeat(MOST_TEXT + 5).as_bytes()).unwrap();
        assert!(long.cut && long.text.chars().count() == MOST_TEXT);

        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"<w:document><w:body><w:p w:x=\"1\"><w:r><w:t xml:space=\"preserve\">Fish &amp; </w:t><w:t>chips</w:t></w:r></w:p><w:p/><w:p><w:r><w:tab/><w:t>Two</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:pPr><w:tabs><w:tab w:val=\"left\"/></w:tabs></w:pPr><w:r><w:t>Basil</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>9</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>End</w:t></w:r></w:p></w:body></w:document>").unwrap();
        let doc = z.finish().unwrap().into_inner();
        assert_eq!(put("d.docx", &doc).unwrap().text, "Fish & chips\n\tTwo\nBasil\t9\nEnd");

        let mut png = vec![];
        image::DynamicImage::new_rgba8(3000, 1500).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let p = put("p.png", &png).unwrap();
        let back = image::load_from_memory(&base64::engine::general_purpose::STANDARD.decode(&p.picture).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (1344, 672));
        assert!(back.to_rgb8().get_pixel(5, 5).0[0] > 250, "see-through turns white");
        std::fs::remove_dir_all(dir).unwrap();

        let kept = serde_json::to_string(&[&p, &Attached { name: "a.txt".into(), text: "secret".into(), ..Default::default() }]).unwrap();
        assert_eq!(kept, r#"[{"name":"p.png"},{"name":"a.txt","text":"secret"}]"#, "pictures are never written down");
        let back: Vec<Attached> = serde_json::from_str(&kept).unwrap();
        assert!(back[0].is_gone() && with_files("Hi", &back).contains("can't be seen any more"));

        assert!(with_files("What is it?", &[Attached { name: "a.txt".into(), text: "hello".into(), ..Default::default() }, p]).ends_with("hello\n</file>\n\nWhat is it?"));
        assert_eq!(room(100, 0, 8192), 8192);
        assert_eq!(room(60_000, 0, 8192), 24_576);
        assert_eq!(room(1_000_000, 0, 8192), 40_960);
    }
}
