//! Small copies of photos for the grid, kept in a cache folder of the
//! library's own. They are made from your photos, which are only read.

use crate::error::{Error, Result};
use crate::meta::Kind;
use crate::store::Photo;
use image::{DynamicImage, ImageReader};
use std::path::{Path, PathBuf};

/// Where a photo's thumbnail of this size is, or would be. It is named
/// after the file's fingerprint, so a photo that is moved or renamed keeps
/// its thumbnail, and two copies of one photo share one.
pub fn thumbnail_path(cache: &Path, photo: &Photo, size: u32) -> PathBuf {
    let hash: String = photo.hash.chars().filter(|c| c.is_ascii_hexdigit()).take(64).collect();
    let (front, rest) = hash.split_at(hash.len().min(2));
    cache.join(size.to_string()).join(front).join(format!("{rest}.jpg"))
}

/// Turns the picture the right way up, going by what the camera recorded.
fn upright(image: DynamicImage, orientation: u8) -> DynamicImage {
    match orientation {
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.rotate90().fliph(),
        6 => image.rotate90(),
        7 => image.rotate270().fliph(),
        8 => image.rotate270(),
        _ => image,
    }
}

/// Reads a photo in one of the formats the image library knows.
fn read_picture(photo: &Photo) -> Result<DynamicImage> {
    let mut reader = ImageReader::open(&photo.path)
        .map_err(|e| Error::Io(format!("{}: {e}", photo.path)))?
        .with_guessed_format()
        .map_err(|e| Error::Io(e.to_string()))?;
    // A file that claims to be enormous is refused, not given all the memory.
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(768 * 1024 * 1024);
    limits.max_image_width = Some(40_000);
    limits.max_image_height = Some(40_000);
    reader.limits(limits);
    reader.decode().map_err(|e| match e {
        image::ImageError::Unsupported(_) => Error::Unsupported(format!("{} is in a format that cannot be shown yet", photo.name)),
        other => Error::Io(format!("{}: {other}", photo.name)),
    })
}

/// The photo's thumbnail, no larger than `size` on its longer side, made
/// now if it is not in the cache yet. Videos, and photo formats this
/// engine has no reader for, give `Error::Unsupported`.
pub fn thumbnail(cache: &Path, photo: &Photo, size: u32) -> Result<PathBuf> {
    let size = size.clamp(32, 4096);
    let out = thumbnail_path(cache, photo, size);
    if out.is_file() {
        return Ok(out);
    }
    if photo.kind == Kind::Video {
        return Err(Error::Unsupported("videos have no thumbnail yet".into()));
    }
    let source = Path::new(&photo.path);
    let image = if crate::heic::is_heic(source) {
        if !source.is_file() {
            return Err(Error::Io(format!("{} is no longer there", photo.path)));
        }
        let picture = crate::heic::decode(source).ok_or_else(|| {
            Error::Unsupported(format!("{} is a HEIC photo, which this computer cannot show yet", photo.name))
        })?;
        DynamicImage::ImageRgb8(picture)
    } else {
        read_picture(photo)?
    };
    let small = upright(image.thumbnail(size, size), photo.orientation).to_rgb8();
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Written beside its final name and moved into place, so a half-written
    // thumbnail is never shown.
    let part = out.with_extension(format!("part{}", std::process::id()));
    let saved = (|| -> Result<()> {
        let file = std::fs::File::create(&part)?;
        let mut writer = std::io::BufWriter::new(file);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, 82)
            .encode_image(&small)
            .map_err(|e| Error::Io(e.to_string()))?;
        Ok(())
    })();
    if let Err(e) = saved.and_then(|_| std::fs::rename(&part, &out).map_err(Error::from)) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    Ok(out)
}
