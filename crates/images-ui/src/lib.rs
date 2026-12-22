//! Fleece's Images tab: its screens. Pictures and the words for them stay in memory unless the
//! user saves a picture.

mod app;
mod batch;
mod batch_view;
mod dialogs;
pub mod view;
mod worker;

pub use app::{App, Tab, Use};
pub use dialogs::show as dialogs;

/// Everything Images can download.
pub fn packs() -> &'static [images_core::model::Pack] {
    images_core::model::PACKS
}
