//! Makes a small folder of made-up photos to try Kamome on, without
//! pointing it at your own.
//!
//!   cargo run --example make_sample -- /tmp/kamome-sample
//!   KAMOME_DB=/tmp/kamome-try.db cargo run --bin kamome-cli -- add /tmp/kamome-sample

#[path = "../tests/common/mod.rs"]
mod common;

use common::{jpeg, mp4, png, About};
use std::path::PathBuf;

fn main() {
    let Some(root) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: make_sample <new folder>");
        std::process::exit(2);
    };
    if root.exists() {
        eprintln!("{} already exists; give a folder that does not, so nothing of yours is overwritten", root.display());
        std::process::exit(1);
    }
    let phone = About { make: Some("Apple"), model: Some("iPhone 15"), ..About::default() };
    let colours: [[u8; 3]; 6] = [[30, 110, 180], [200, 80, 60], [70, 160, 90], [230, 180, 60], [120, 90, 170], [60, 170, 170]];
    let mut n = 0;
    let mut photo = |folder: &str, name: &str, when: &'static str, tall: bool, place: Option<(f64, f64)>| {
        let (w, h) = if tall { (480, 640) } else { (640, 480) };
        jpeg(&root.join(folder).join(name), w, h, colours[n % colours.len()], &About { taken: Some(when), place, ..phone.clone() });
        n += 1;
    };
    photo("2024/Lake", "IMG_0101.jpg", "2024:07:04 10:00:00", false, Some((44.7631, -85.6206)));
    photo("2024/Lake", "IMG_0102.jpg", "2024:07:04 10:20:00", false, Some((44.7631, -85.6206)));
    photo("2024/Lake", "IMG_0103.jpg", "2024:07:04 19:45:00", true, None);
    photo("2024/Lake", "IMG_0104.jpg", "2024:07:05 09:00:00", false, None);
    photo("2025", "IMG_0310.jpg", "2025:12:25 08:30:00", false, None);
    photo("2025", "IMG_0311.jpg", "2025:12:25 08:31:00", true, None);
    photo("2026/Garden", "IMG_0501.jpg", "2026:05:01 08:00:00", false, None);
    photo("2026/Garden", "IMG_0502.jpg", "2026:05:01 08:05:00", false, None);
    photo("2026/Party", "IMG_0610.jpg", "2026:07:04 18:30:00", false, None);
    photo("2026/Party", "IMG_0611.jpg", "2026:07:04 18:40:00", true, None);
    photo("2026/Party", "IMG_0612.jpg", "2026:07:04 21:10:00", false, None);
    jpeg(&root.join("2026/Party/sideways.jpg"), 480, 640, [90, 90, 90], &About { taken: Some("2026:07:04 20:00:00"), orientation: Some(6), make: Some("Canon"), model: Some("Canon EOS R6"), ..About::default() });
    mp4(&root.join("2026/Party/clip.mp4"), 1_783_200_000);
    png(&root.join("Screenshot.png"), 400, 300);
    println!("Made 14 sample photos and videos in {}", root.display());
}
