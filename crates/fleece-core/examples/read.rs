//! read <file>...: shows what Fleece gets out of files added to a chat.
fn main() {
    for p in std::env::args().skip(1) {
        match fleece_core::files::read(p.as_ref()) {
            Ok(f) => println!("== {}: {} letters, picture {}, cut {}\n{}", f.name, f.text.len(), f.picture.len(), f.cut, f.text.chars().take(500).collect::<String>()),
            Err(e) => println!("== {p}: {e}"),
        }
    }
}
