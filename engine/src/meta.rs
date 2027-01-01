//! What a photo or video file says about itself: when and where it was
//! taken, its size in pixels, which way up it is, and the camera.

use chrono::{Local, NaiveDate, TimeZone};
use exif::{In, Tag, Value};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Photo => "photo",
            Kind::Video => "video",
        }
    }
}

/// Whether a file is a photo or a video, going by its name. `None` for
/// anything else, which the library leaves alone.
pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "heic" | "heif" | "webp" | "gif" | "tif" | "tiff" | "avif" | "dng" => Some(Kind::Photo),
        "mov" | "mp4" | "m4v" => Some(Kind::Video),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    /// When it was taken, as the clock on the wall showed then, in seconds
    /// (counted as if that clock were UTC). A photo taken at noon stays a
    /// noon photo wherever it is looked at.
    pub taken: Option<i64>,
    /// Where `taken` came from: "exif", "video" or "" when unknown.
    pub taken_from: &'static str,
    pub width: u32,
    pub height: u32,
    /// The EXIF orientation, 1 to 8; 1 is upright.
    pub orientation: u8,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera: String,
}

/// "2026:07:04 18:30:00" as wall-clock seconds.
fn parse_exif_time(text: &str) -> Option<i64> {
    let t = text.trim().trim_end_matches('\0');
    let (date, time) = t.split_once(' ')?;
    let mut d = date.split([':', '-']).map(|p| p.parse::<u32>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut h = time.split(':').map(|p| p.trim().parse::<u32>().ok());
    let (hh, mm, ss) = (h.next()??, h.next()??, h.next().flatten().unwrap_or(0));
    // Cameras with no clock set write zeros; that is no date at all.
    if y < 1900 {
        return None;
    }
    Some(NaiveDate::from_ymd_opt(y as i32, m, day)?.and_hms_opt(hh, mm, ss.min(59))?.and_utc().timestamp())
}

fn degrees(value: &Value, reference: Option<&Value>) -> Option<f64> {
    let Value::Rational(parts) = value else { return None };
    if parts.len() < 3 || parts.iter().any(|p| p.denom == 0) {
        return None;
    }
    let d = parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0;
    let negative = match reference {
        Some(Value::Ascii(text)) => text.first().and_then(|t| t.first()).map(|c| matches!(c, b'S' | b'W')).unwrap_or(false),
        _ => false,
    };
    let d = if negative { -d } else { d };
    (d.is_finite() && d.abs() <= 180.0).then_some(d)
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Ascii(parts) => parts
            .iter()
            .map(|p| String::from_utf8_lossy(p).trim_matches(['\0', ' ']).to_string())
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

/// The creation time in a QuickTime or MP4 video, as unix seconds (UTC).
/// These files are a run of boxes, each a length, a four-letter name and a
/// body; the time is in the "mvhd" box inside the "moov" box.
fn video_created(path: &Path) -> Option<i64> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    // Finds a box by name between `from` and `to`; gives where its body is.
    fn find(file: &mut File, mut from: u64, to: u64, name: &[u8; 4]) -> Option<(u64, u64)> {
        // A damaged file must not make this walk forever.
        for _ in 0..10_000 {
            if from + 8 > to {
                return None;
            }
            file.seek(SeekFrom::Start(from)).ok()?;
            let mut head = [0u8; 8];
            file.read_exact(&mut head).ok()?;
            let mut size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
            let mut body = from + 8;
            if size == 1 {
                let mut large = [0u8; 8];
                file.read_exact(&mut large).ok()?;
                size = u64::from_be_bytes(large);
                body = from + 16;
            } else if size == 0 {
                size = to - from;
            }
            if size < body - from || from + size > to {
                return None;
            }
            if &head[4..8] == name {
                return Some((body, from + size));
            }
            from += size;
        }
        None
    }
    let (moov, moov_end) = find(&mut file, 0, len, b"moov")?;
    let (mvhd, _) = find(&mut file, moov, moov_end, b"mvhd")?;
    file.seek(SeekFrom::Start(mvhd)).ok()?;
    let mut head = [0u8; 12];
    file.read_exact(&mut head).ok()?;
    let seconds = if head[0] == 1 {
        u64::from_be_bytes([head[4], head[5], head[6], head[7], head[8], head[9], head[10], head[11]])
    } else {
        u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as u64
    };
    // Counted from the start of 1904; zero means it was never set.
    const FROM_1904: u64 = 2_082_844_800;
    (seconds > FROM_1904).then(|| (seconds - FROM_1904) as i64)
}

/// A moment as this computer's wall clock shows it, in wall-clock seconds.
pub fn wall_clock(unix: i64) -> i64 {
    Local.timestamp_opt(unix, 0).single().map(|t| t.naive_local().and_utc().timestamp()).unwrap_or(unix)
}

/// Reads what the file says about itself. A file that says nothing, or
/// cannot be read, gives an empty answer, never an error: the library
/// still lists it, by its file date.
pub fn read(path: &Path, kind: Kind) -> Meta {
    let mut meta = Meta { orientation: 1, ..Meta::default() };
    if kind == Kind::Video {
        if let Some(created) = video_created(path) {
            meta.taken = Some(wall_clock(created));
            meta.taken_from = "video";
        }
        return meta;
    }
    let heic = crate::heic::is_heic(path);
    if let Ok((w, h)) = image::image_dimensions(path) {
        meta.width = w;
        meta.height = h;
    } else if let Some((w, h)) = heic.then(|| crate::heic::dimensions(path)).flatten() {
        meta.width = w;
        meta.height = h;
    }
    let Ok(file) = File::open(path) else { return meta };
    let Ok(exif) = exif::Reader::new().read_from_container(&mut BufReader::new(file)) else { return meta };
    let get = |tag: Tag| exif.get_field(tag, In::PRIMARY).map(|f| &f.value);
    for tag in [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(at) = get(tag).map(text_of).and_then(|t| parse_exif_time(&t)) {
            meta.taken = Some(at);
            meta.taken_from = "exif";
            break;
        }
    }
    // A HEIC picture is turned as it is read (see `heic`), so its
    // orientation is always "upright" here.
    if let Some(o) = get(Tag::Orientation).and_then(|v| v.get_uint(0)).filter(|_| !heic) {
        if (1..=8).contains(&o) {
            meta.orientation = o as u8;
        }
    }
    if meta.width == 0 || meta.height == 0 {
        let side = |tag: Tag| get(tag).and_then(|v| v.get_uint(0)).unwrap_or(0);
        meta.width = side(Tag::PixelXDimension);
        meta.height = side(Tag::PixelYDimension);
    }
    let (lat, lon) = (
        get(Tag::GPSLatitude).and_then(|v| degrees(v, get(Tag::GPSLatitudeRef))),
        get(Tag::GPSLongitude).and_then(|v| degrees(v, get(Tag::GPSLongitudeRef))),
    );
    // Both or neither, within the globe, and not the 0,0 some phones write
    // when they had no fix.
    if let (Some(lat), Some(lon)) = (lat, lon) {
        if lat.abs() <= 90.0 && !(lat == 0.0 && lon == 0.0) {
            meta.lat = Some(lat);
            meta.lon = Some(lon);
        }
    }
    let (make, model) = (get(Tag::Make).map(text_of).unwrap_or_default(), get(Tag::Model).map(text_of).unwrap_or_default());
    // "Apple" + "iPhone 15" reads well; "Canon" + "Canon EOS R6" would say it twice.
    meta.camera = if model.to_lowercase().starts_with(&make.to_lowercase()) { model } else { format!("{make} {model}").trim().to_string() };
    meta
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exif_times_are_read_as_wall_clock() {
        let at = |y, m, d, h, min, s| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, s).unwrap().and_utc().timestamp();
        assert_eq!(parse_exif_time("2026:07:04 18:30:05"), Some(at(2026, 7, 4, 18, 30, 5)));
        assert_eq!(parse_exif_time("2026-07-04 18:30:05\0"), Some(at(2026, 7, 4, 18, 30, 5)));
        assert_eq!(parse_exif_time("2026:07:04 18:30"), Some(at(2026, 7, 4, 18, 30, 0)));
        // A camera whose clock was never set.
        assert_eq!(parse_exif_time("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_time("2026:13:40 99:99:99"), None);
        assert_eq!(parse_exif_time("yesterday"), None);
        assert_eq!(parse_exif_time(""), None);
    }

    #[test]
    fn files_are_told_apart_by_name() {
        assert_eq!(kind_of(Path::new("a/IMG_0001.HEIC")), Some(Kind::Photo));
        assert_eq!(kind_of(Path::new("a/b.jpeg")), Some(Kind::Photo));
        assert_eq!(kind_of(Path::new("clip.MOV")), Some(Kind::Video));
        assert_eq!(kind_of(Path::new("notes.txt")), None);
        assert_eq!(kind_of(Path::new("jpg")), None);
        assert_eq!(kind_of(Path::new(".hidden")), None);
    }
}
