//! Saving a chat as a document: Word, or Markdown text.

use std::io::Write;

use fleece_core::Chat;

use crate::markdown::{Block, Span, parse};

fn who(role: &str) -> &'static str {
    if role == "user" { "You" } else { "Answer" }
}

pub fn markdown(chat: &Chat) -> String {
    let mut out = format!("# {}\n", chat.title);
    for m in &chat.messages {
        out += &format!("\n## {}\n\n", who(&m.role));
        for f in &m.files {
            out += &format!("*File: {}*\n\n", f.name);
        }
        out += m.content.trim();
        out.push('\n');
    }
    out
}

fn escape(text: &str) -> String {
    // Marks XML has no room for would make Word refuse the whole file.
    let text: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\t' | '\n')).collect();
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn run(s: &Span, bold: bool) -> String {
    let mut look = String::new();
    if s.code {
        look += r#"<w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/>"#;
    }
    if s.bold || bold {
        look += "<w:b/>";
    }
    if s.italic {
        look += "<w:i/>";
    }
    if s.strike {
        look += "<w:strike/>";
    }
    let text = escape(&s.text).replace('\n', r#"</w:t><w:br/><w:t xml:space="preserve">"#);
    format!(r#"<w:r><w:rPr>{look}</w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn para(style: &str, indent: u32, runs: &str) -> String {
    let style = if style.is_empty() { String::new() } else { format!(r#"<w:pStyle w:val="{style}"/>"#) };
    let indent = if indent == 0 { String::new() } else { format!(r#"<w:ind w:left="{}"/>"#, indent * 360) };
    format!("<w:p><w:pPr>{style}{indent}</w:pPr>{runs}</w:p>")
}

fn runs(spans: &[Span], bold: bool) -> String {
    spans.iter().map(|s| run(s, bold)).collect()
}

fn plain(text: &str) -> Span {
    Span { text: text.into(), ..Default::default() }
}

fn blocks(list: &[Block], indent: u32, out: &mut String) {
    for b in list {
        match b {
            Block::Para(s) => *out += &para("", indent, &runs(s, false)),
            Block::Heading(n, s) => *out += &para(&format!("Heading{}", (n + 2).min(4)), indent, &runs(s, false)),
            Block::Code { code, .. } => *out += &para("Code", indent, &run(&plain(code.trim_end()), false)),
            Block::Quote(inner) => blocks(inner, indent + 1, out),
            Block::Rule => *out += &para("", indent, ""),
            Block::List { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    let mark = start.map_or("•  ".to_string(), |n| format!("{}.  ", n + i as u64));
                    let mut rest = item.as_slice();
                    let mut first = run(&plain(&mark), false);
                    if let Some(Block::Para(s)) = item.first() {
                        first += &runs(s, false);
                        rest = &item[1..];
                    }
                    *out += &para("", indent + 1, &first);
                    blocks(rest, indent + 1, out);
                }
            }
            Block::Table { head, rows } => {
                let line = r#"w:val="single" w:sz="4" w:space="0" w:color="999999""#;
                let edges: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|e| format!("<w:{e} {line}/>")).collect();
                let row = |cells: &Vec<Vec<Span>>, bold| {
                    let cells: String = cells.iter().map(|c| format!("<w:tc><w:tcPr/>{}</w:tc>", para("", 0, &runs(c, bold)))).collect();
                    format!("<w:tr>{cells}</w:tr>")
                };
                let columns = "<w:gridCol/>".repeat(head.len());
                *out += &format!(r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblBorders>{edges}</w:tblBorders></w:tblPr><w:tblGrid>{columns}</w:tblGrid>"#);
                *out += &row(head, true);
                rows.iter().for_each(|r| *out += &row(r, false));
                *out += "</w:tbl>";
                *out += &para("", indent, "");
            }
        }
    }
}

pub fn word(chat: &Chat) -> Result<Vec<u8>, String> {
    let mut body = para("Title", 0, &run(&plain(&chat.title), false));
    for m in &chat.messages {
        body += &para("Heading2", 0, &run(&plain(who(&m.role)), false));
        for f in &m.files {
            body += &para("", 0, &run(&Span { italic: true, ..plain(&format!("File: {}", f.name)) }, false));
        }
        if m.role == "user" {
            body += &para("", 0, &run(&plain(m.content.trim()), false));
        } else {
            blocks(&parse(&m.content), 0, &mut body);
        }
    }
    let space = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let top = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let style = |id: &str, name: &str, size: u32, bold: bool, before: u32| {
        let bold = if bold { "<w:b/>" } else { "" };
        format!(r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{name}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="{before}" w:after="80"/></w:pPr><w:rPr>{bold}<w:sz w:val="{size}"/></w:rPr></w:style>"#)
    };
    let styles = format!(
        r#"{top}<w:styles {space}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="264" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>{}{}{}{}<w:style w:type="paragraph" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="F2F2F2"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/><w:sz w:val="19"/></w:rPr></w:style></w:styles>"#,
        style("Title", "Title", 40, true, 0),
        style("Heading2", "heading 2", 28, true, 280),
        style("Heading3", "heading 3", 25, true, 200),
        style("Heading4", "heading 4", 23, true, 160),
    );
    let parts = [
        ("[Content_Types].xml", format!(r#"{top}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#)),
        ("_rels/.rels", format!(r#"{top}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/_rels/document.xml.rels", format!(r#"{top}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#)),
        ("word/styles.xml", styles),
        ("word/document.xml", format!("{top}<w:document {space}><w:body>{body}<w:sectPr/></w:body></w:document>")),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let fail = |e: String| format!("Couldn't make the document: {e}");
    for (name, text) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).map_err(|e| fail(e.to_string()))?;
        zip.write_all(text.as_bytes()).map_err(|e| fail(e.to_string()))?;
    }
    zip.finish().map(|c| c.into_inner()).map_err(|e| fail(e.to_string()))
}

/// Asks where, and saves it. None when that was cancelled.
pub fn ask(chat: &Chat, as_word: bool) -> Option<Result<String, String>> {
    let kind = if as_word { "docx" } else { "md" };
    let name: String = chat.title.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { ' ' }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() { "Chat".into() } else { name };
    let mut dialog = rfd::FileDialog::new().add_filter(if as_word { "Word" } else { "Markdown" }, &[kind]).set_file_name(format!("{name}.{kind}"));
    if let Some(dir) = dirs::document_dir() {
        dialog = dialog.set_directory(dir);
    }
    let mut path = dialog.save_file()?;
    if path.extension().is_none() {
        path.set_extension(kind);
    }
    let bytes = if as_word { word(chat) } else { Ok(markdown(chat).into_bytes()) };
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    Some(bytes.and_then(|b| std::fs::write(&path, b).map_err(|e| format!("Couldn't save it: {e}"))).map(|_| format!("Saved {name}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fleece_core::Message;

    #[test]
    fn a_saved_chat_reads_back() {
        let mut chat = Chat::new("m");
        chat.title = "Tea & <cake>".into();
        chat.messages = vec![Message::new("user", "Which\ntea?\u{0}"), Message::new("assistant", "# Tea\n\n- **Green** `x<1`\n- Black\n\n| A | B |\n|---|---|\n| one | two |\n\n```py\nif a < b:\n    pass\n```")];
        let path = std::env::temp_dir().join(format!("fleece-save-{}.docx", fleece_core::new_id()));
        std::fs::write(&path, word(&chat).unwrap()).unwrap();
        let back = fleece_core::files::read(&path).unwrap().text;
        std::fs::remove_file(&path).unwrap();
        for part in ["Tea & <cake>", "Green", "x<1", "one", "if a < b:"] {
            assert!(back.contains(part), "{part} is missing from {back}");
        }
        assert!(markdown(&chat).starts_with("# Tea & <cake>\n\n## You\n\nWhich\ntea?"));
    }
}
