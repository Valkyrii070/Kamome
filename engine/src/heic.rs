//! Reading HEIC photos, the iPhone's usual format, through libheif.
//!
//! A HEIC file carries its own turn and mirror, and libheif applies them
//! as it reads. So a picture read here is already the right way up, and
//! the camera's separate note of which way it was held must not be
//! applied a second time.

use std::path::Path;

/// Whether a file is HEIC going by its name.
pub(crate) fn is_heic(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "heic" | "heif"))
        .unwrap_or(false)
}

/// The picture's size as it is shown, after its own turn is applied.
#[cfg(feature = "heic")]
pub(crate) fn dimensions(path: &Path) -> Option<(u32, u32)> {
    let ctx = libheif_rs::HeifContext::read_from_file(path.to_str()?).ok()?;
    let handle = ctx.primary_image_handle().ok()?;
    Some((handle.width(), handle.height()))
}

#[cfg(not(feature = "heic"))]
pub(crate) fn dimensions(_path: &Path) -> Option<(u32, u32)> {
    None
}

/// The picture itself, upright. `None` when this build cannot read HEIC,
/// or the file could not be read (a missing decoder on this computer
/// counts: see the README).
#[cfg(feature = "heic")]
pub(crate) fn decode(path: &Path) -> Option<image::RgbImage> {
    use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};
    let ctx = HeifContext::read_from_file(path.to_str()?).ok()?;
    let handle = ctx.primary_image_handle().ok()?;
    // A file that claims to be enormous is refused.
    if handle.width() > 40_000 || handle.height() > 40_000 {
        return None;
    }
    let picture = LibHeif::new().decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), None).ok()?;
    let plane = picture.planes().interleaved?;
    let (width, height, stride) = (plane.width as usize, plane.height as usize, plane.stride);
    if stride < width * 3 || plane.data.len() < stride * height.saturating_sub(1) + width * 3 {
        return None;
    }
    // Rows are padded; copy the pixels of each without the padding.
    let mut pixels = Vec::with_capacity(width * height * 3);
    for row in 0..height {
        pixels.extend_from_slice(&plane.data[row * stride..row * stride + width * 3]);
    }
    image::RgbImage::from_raw(width as u32, height as u32, pixels)
}

#[cfg(not(feature = "heic"))]
pub(crate) fn decode(_path: &Path) -> Option<image::RgbImage> {
    None
}
