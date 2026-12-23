//! Fleece's Images tab: its screens. Pictures and the words for them stay in memory unless the
//! user saves a picture.

mod app;
mod batch;
mod batch_view;
mod dialogs;
mod touch;
pub mod view;
mod worker;

pub use app::{App, Tab, Use};
pub use dialogs::show as dialogs;

/// Test mode: a finished row in the Batch list, from a picture file.
pub fn add_finished(app: &mut App, file: &std::path::Path) -> std::io::Result<()> {
    let name = file.file_stem().map(|n| n.to_string_lossy().replace('-', " ")).unwrap_or_default();
    let picture = Some(std::sync::Arc::new(std::fs::read(file)?));
    app.batch.list.items.push(images_core::batch::Item { title: name.clone(), prompt: name, status: images_core::batch::Status::Done, picture, ..Default::default() });
    Ok(())
}

/// Everything Images can download.
pub fn packs() -> &'static [images_core::model::Pack] {
    images_core::model::PACKS
}
