//! Makes small photo and video files to test with.
#![allow(dead_code)]

use exif::experimental::Writer;
use exif::{Field, In, Rational, Tag, Value};
use std::path::Path;

/// What to write into a test photo about itself.
#[derive(Default, Clone)]
pub struct About {
    /// "2026:07:04 18:30:00"
    pub taken: Option<&'static str>,
    pub orientation: Option<u16>,
    /// (latitude, longitude) in degrees; negative is south or west.
    pub place: Option<(f64, f64)>,
    pub make: Option<&'static str>,
    pub model: Option<&'static str>,
}

fn dms(value: f64) -> Value {
    let v = value.abs();
    let (d, m) = (v.floor(), ((v - v.floor()) * 60.0).floor());
    let s = ((v - d) * 3600.0 - m * 60.0) * 1000.0;
    Value::Rational(vec![
        Rational { num: d as u32, denom: 1 },
        Rational { num: m as u32, denom: 1 },
        Rational { num: s.round() as u32, denom: 1000 },
    ])
}

/// A JPEG of one colour, `width` by `height`, with a bright strip along
/// its top edge so a test can tell which way up it is.
pub fn jpeg(path: &Path, width: u32, height: u32, rgb: [u8; 3], about: &About) {
    let image = image::RgbImage::from_fn(width, height, |_, y| if y < height / 4 { image::Rgb([255, 255, 255]) } else { image::Rgb(rgb) });
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&image).unwrap();

    let ascii = |text: &str| Value::Ascii(vec![text.as_bytes().to_vec()]);
    let mut fields: Vec<Field> = Vec::new();
    let mut push = |tag: Tag, value: Value| fields.push(Field { tag, ifd_num: In::PRIMARY, value });
    if let Some(taken) = about.taken {
        push(Tag::DateTimeOriginal, ascii(taken));
    }
    if let Some(o) = about.orientation {
        push(Tag::Orientation, Value::Short(vec![o]));
    }
    if let Some(make) = about.make {
        push(Tag::Make, ascii(make));
    }
    if let Some(model) = about.model {
        push(Tag::Model, ascii(model));
    }
    if let Some((lat, lon)) = about.place {
        push(Tag::GPSLatitudeRef, ascii(if lat < 0.0 { "S" } else { "N" }));
        push(Tag::GPSLatitude, dms(lat));
        push(Tag::GPSLongitudeRef, ascii(if lon < 0.0 { "W" } else { "E" }));
        push(Tag::GPSLongitude, dms(lon));
    }
    if !fields.is_empty() {
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut blob = std::io::Cursor::new(Vec::new());
        writer.write(&mut blob, false).unwrap();
        let blob = blob.into_inner();
        // The details go in a block of their own right after the file's
        // first two bytes.
        let mut block = vec![0xFF, 0xE1];
        block.extend(((blob.len() + 8) as u16).to_be_bytes());
        block.extend(b"Exif\0\0");
        block.extend(blob);
        bytes.splice(2..2, block);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

pub fn png(path: &Path, width: u32, height: u32) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    image::RgbImage::from_pixel(width, height, image::Rgb([10, 120, 200])).save(path).unwrap();
}

/// The smallest thing that passes for an MP4: a header, then a "moov" box
/// holding an "mvhd" box that says when it was made (unix seconds, UTC).
pub fn mp4(path: &Path, created_unix: u64) {
    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend(name);
        out.extend(body);
        out
    }
    let mut mvhd = vec![0u8; 4];
    mvhd.extend(((created_unix + 2_082_844_800) as u32).to_be_bytes());
    mvhd.extend([0u8; 92]);
    let mut bytes = boxed(b"ftyp", b"isom\0\0\0\0isom");
    bytes.extend(boxed(b"free", &[0u8; 16]));
    bytes.extend(boxed(b"moov", &boxed(b"mvhd", &mvhd)));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}
