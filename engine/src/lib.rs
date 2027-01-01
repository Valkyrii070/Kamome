//! The photo library behind Kamome.
//!
//! It finds the photos and videos in the folders you point it at, reads
//! when and where each was taken, and keeps albums and favourites in a
//! small database of its own. Place names are worked out on this
//! computer. It only ever reads your photo folders:
//! nothing in them is changed, moved or deleted. Thumbnails go in a
//! separate cache folder.

pub mod error;
mod heic;
pub mod meta;
pub mod place;
pub mod scan;
pub mod store;
pub mod thumb;

pub use error::{Error, Result};
pub use meta::{Kind, Meta};
pub use scan::{scan, ScanReport};
pub use store::{Album, Event, Filter, Folder, Memory, Photo, Store};
pub use thumb::thumbnail;
