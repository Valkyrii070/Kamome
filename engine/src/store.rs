//! The library's own database: which photos there are, when they were
//! taken, and your albums and favourites. It holds facts about your
//! photos, never the photos themselves.

use crate::error::{Error, Result};
use crate::backup::Target;
use crate::meta::{Kind, Meta};
use chrono::{DateTime, Datelike, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS folder (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS photo (
  id INTEGER PRIMARY KEY,
  folder_id INTEGER NOT NULL REFERENCES folder(id),
  path TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  hash TEXT NOT NULL,
  taken INTEGER NOT NULL,
  taken_from TEXT NOT NULL,
  width INTEGER NOT NULL DEFAULT 0,
  height INTEGER NOT NULL DEFAULT 0,
  orientation INTEGER NOT NULL DEFAULT 1,
  lat REAL,
  lon REAL,
  camera TEXT NOT NULL DEFAULT '',
  favorite INTEGER NOT NULL DEFAULT 0,
  hidden INTEGER NOT NULL DEFAULT 0,
  missing INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS photo_taken ON photo(taken);
CREATE INDEX IF NOT EXISTS photo_hash ON photo(hash);
CREATE TABLE IF NOT EXISTS album (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS backup_target (
  id INTEGER PRIMARY KEY,
  url TEXT NOT NULL UNIQUE,
  user TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS backed_up (
  target_id INTEGER NOT NULL REFERENCES backup_target(id),
  hash TEXT NOT NULL,
  remote TEXT NOT NULL,
  PRIMARY KEY (target_id, hash)
);
CREATE TABLE IF NOT EXISTS album_photo (
  album_id INTEGER NOT NULL REFERENCES album(id),
  photo_id INTEGER NOT NULL REFERENCES photo(id),
  PRIMARY KEY (album_id, photo_id)
);
";

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub id: i64,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    pub id: i64,
    pub path: String,
    /// The file's name, without its folder.
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// When it was taken, in wall-clock seconds (see `Meta::taken`).
    pub taken: i64,
    /// "exif", "video", or "file" when only the file's own date was known.
    pub taken_from: String,
    pub width: u32,
    pub height: u32,
    pub orientation: u8,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera: String,
    /// The nearest town to where it was taken, or empty.
    pub place: String,
    /// The file's fingerprint: the same for two copies of one photo.
    pub hash: String,
    pub favorite: bool,
    pub hidden: bool,
}

impl Photo {
    /// The day it was taken.
    pub fn day(&self) -> NaiveDate {
        day_of(self.taken)
    }
}

fn day_of(wall: i64) -> NaiveDate {
    DateTime::from_timestamp(wall, 0).map(|t| t.date_naive()).unwrap_or_default()
}

fn stamp(day: NaiveDate) -> i64 {
    day.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp()).unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub id: i64,
    pub name: String,
    pub count: u32,
    /// The newest photo in it, to show on its cover.
    pub cover: Option<i64>,
}

/// Photos from the same day in an earlier year.
#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub year: i32,
    pub years_ago: i32,
    pub photos: Vec<Photo>,
}

/// A run of photos taken close together: an outing, a party, a trip.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub first: NaiveDate,
    pub last: NaiveDate,
    pub count: u32,
    /// Up to six of its photos, favourites first, for a mosaic.
    pub covers: Vec<i64>,
}

/// Which photos to list. The default is everything that is not hidden.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Taken on or after this day.
    pub from: Option<NaiveDate>,
    /// Taken on or before this day.
    pub to: Option<NaiveDate>,
    pub album: Option<i64>,
    pub favorites: bool,
    /// Only hidden photos, in place of everything but them.
    pub hidden: bool,
    pub kind: Option<Kind>,
    /// Words to look for in the file name, the camera, the place or an
    /// album's name.
    pub text: String,
    /// At most this many; 0 for all.
    pub limit: u32,
    pub offset: u32,
}

const COLUMNS: &str = "p.id, p.path, p.name, p.kind, p.size, p.taken, p.taken_from, p.width, p.height,
    p.orientation, p.lat, p.lon, p.camera, p.hash, p.favorite, p.hidden, p.place";

fn to_photo(r: &Row) -> rusqlite::Result<Photo> {
    Ok(Photo {
        id: r.get(0)?,
        path: r.get(1)?,
        name: r.get(2)?,
        kind: if r.get::<_, String>(3)? == "video" { Kind::Video } else { Kind::Photo },
        size: r.get::<_, i64>(4)? as u64,
        taken: r.get(5)?,
        taken_from: r.get(6)?,
        width: r.get(7)?,
        height: r.get(8)?,
        orientation: r.get(9)?,
        lat: r.get(10)?,
        lon: r.get(11)?,
        camera: r.get(12)?,
        hash: r.get(13)?,
        favorite: r.get(14)?,
        hidden: r.get(15)?,
        place: r.get(16)?,
    })
}

/// What the scan found out about one file.
pub(crate) struct Seen<'a> {
    pub folder_id: i64,
    pub path: &'a str,
    pub name: &'a str,
    pub kind: Kind,
    pub size: u64,
    pub mtime: i64,
    pub hash: &'a str,
    pub meta: &'a Meta,
    /// The file's own date, used when the file says nothing itself.
    pub file_wall: i64,
}

/// Brings a library made by an earlier version up to date.
fn upgrade(conn: &Connection) -> Result<()> {
    let has = |column: &str| -> Result<bool> {
        let mut st = conn.prepare("SELECT 1 FROM pragma_table_info('photo') WHERE name=?1")?;
        Ok(st.exists(params![column])?)
    };
    if !has("place")? {
        conn.execute_batch("ALTER TABLE photo ADD COLUMN place TEXT NOT NULL DEFAULT ''")?;
    }
    Ok(())
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        // The app reads while a scan or an import writes: wait rather than fail.
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        upgrade(&conn)?;
        Ok(Store { conn })
    }

    pub fn open_in_memory() -> Result<Store> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        upgrade(&conn)?;
        Ok(Store { conn })
    }

    // ----- folders -----

    /// Adds a folder to look for photos in. Its photos appear after the
    /// next scan. A folder inside one already added, or holding one, is
    /// refused, so no photo is listed twice.
    pub fn add_folder(&self, path: &Path) -> Result<Folder> {
        let full = std::fs::canonicalize(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        if !full.is_dir() {
            return Err(Error::Other(format!("{} is not a folder", full.display())));
        }
        let text = full.to_str().ok_or_else(|| Error::Other("that folder's name cannot be stored".into()))?.to_string();
        for other in self.folders()? {
            let (a, b) = (Path::new(&other.path), full.as_path());
            if a == b {
                return Ok(other);
            }
            if a.starts_with(b) || b.starts_with(a) {
                return Err(Error::Other(format!("{} overlaps {}, which is already in the library", text, other.path)));
            }
        }
        self.conn.execute("INSERT INTO folder(path) VALUES (?1)", params![text])?;
        Ok(Folder { id: self.conn.last_insert_rowid(), path: text })
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut st = self.conn.prepare("SELECT id, path FROM folder ORDER BY path")?;
        let rows = st.query_map([], |r| Ok(Folder { id: r.get(0)?, path: r.get(1)? }))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Takes a folder out of the library, with what the library knew of
    /// its photos. The folder and the photos in it are not touched.
    pub fn remove_folder(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM album_photo WHERE photo_id IN (SELECT id FROM photo WHERE folder_id=?1)",
            params![id],
        )?;
        self.conn.execute("DELETE FROM photo WHERE folder_id=?1", params![id])?;
        self.conn.execute("DELETE FROM folder WHERE id=?1", params![id])?;
        Ok(())
    }

    // ----- what the scan records -----

    /// (size, modified time) of each known file in a folder, by path.
    pub(crate) fn known(&self, folder_id: i64) -> Result<std::collections::HashMap<String, (u64, i64, bool)>> {
        let mut st = self.conn.prepare("SELECT path, size, mtime, missing FROM photo WHERE folder_id=?1")?;
        let rows = st.query_map(params![folder_id], |r| {
            Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?)))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Records a file. Returns true when it was new to the library.
    ///
    /// A file with the fingerprint of one that has gone missing is that
    /// photo, moved or renamed: it keeps its number, so its albums and its
    /// favourite mark come along.
    pub(crate) fn record(&self, seen: &Seen) -> Result<bool> {
        let (taken, taken_from) = match seen.meta.taken {
            Some(at) => (at, seen.meta.taken_from),
            None => (seen.file_wall, "file"),
        };
        let existing: Option<i64> =
            self.conn.query_row("SELECT id FROM photo WHERE path=?1", params![seen.path], |r| r.get(0)).optional()?;
        // The same fingerprint under a path where there is no longer a file:
        // that photo, moved here.
        let moved: Option<i64> = match existing {
            Some(_) => None,
            None => {
                let mut st = self.conn.prepare(
                    "SELECT p.id, p.path, f.path FROM photo p JOIN folder f ON f.id=p.folder_id WHERE p.hash=?1 ORDER BY p.id",
                )?;
                let same = st.query_map(params![seen.hash], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
                })?;
                let mut found = None;
                for row in same {
                    let (id, old, root) = row?;
                    // Only when its folder can be reached: a photo on a
                    // drive that is not plugged in has not moved.
                    if Path::new(&root).is_dir() && !Path::new(&old).exists() {
                        found = Some(id);
                        break;
                    }
                }
                found
            }
        };
        let m = seen.meta;
        let place = match (m.lat, m.lon) {
            (Some(lat), Some(lon)) => crate::place::name(lat, lon).unwrap_or_default(),
            _ => String::new(),
        };
        if let Some(id) = existing.or(moved) {
            self.conn.execute(
                "UPDATE photo SET folder_id=?2, path=?3, name=?4, kind=?5, size=?6, mtime=?7, hash=?8, taken=?9,
                 taken_from=?10, width=?11, height=?12, orientation=?13, lat=?14, lon=?15, camera=?16, place=?17, missing=0
                 WHERE id=?1",
                params![
                    id, seen.folder_id, seen.path, seen.name, seen.kind.as_str(), seen.size as i64, seen.mtime,
                    seen.hash, taken, taken_from, m.width, m.height, m.orientation, m.lat, m.lon, m.camera, place
                ],
            )?;
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO photo(folder_id, path, name, kind, size, mtime, hash, taken, taken_from, width, height,
                               orientation, lat, lon, camera, place)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                seen.folder_id, seen.path, seen.name, seen.kind.as_str(), seen.size as i64, seen.mtime, seen.hash,
                taken, taken_from, m.width, m.height, m.orientation, m.lat, m.lon, m.camera, place
            ],
        )?;
        Ok(true)
    }

    /// Marks a file as gone from its folder, or back. A missing photo is
    /// left out of every list but keeps its albums, in case it returns.
    /// Returns whether there was such a photo to mark.
    pub(crate) fn set_missing(&self, path: &str, missing: bool) -> Result<bool> {
        Ok(self.conn.execute("UPDATE photo SET missing=?2 WHERE path=?1", params![path, missing])? > 0)
    }

    /// Runs several changes as one, so a scan of thousands of files is fast
    /// and is either recorded whole or not at all.
    pub(crate) fn in_one_go<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN")?;
        match work() {
            Ok(value) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(value)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    // ----- looking -----

    /// Photos, newest first.
    pub fn photos(&self, filter: &Filter) -> Result<Vec<Photo>> {
        let mut sql = format!("SELECT {COLUMNS} FROM photo p WHERE p.missing=0 AND p.hidden=?1");
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(filter.hidden)];
        let mut add = |clause: &str, value: Box<dyn rusqlite::ToSql>, sql: &mut String| {
            args.push(value);
            sql.push_str(&clause.replace('?', &format!("?{}", args.len())));
        };
        if let Some(from) = filter.from {
            add(" AND p.taken >= ?", Box::new(stamp(from)), &mut sql);
        }
        if let Some(to) = filter.to {
            add(" AND p.taken < ?", Box::new(stamp(to) + 86_400), &mut sql);
        }
        if let Some(album) = filter.album {
            add(" AND p.id IN (SELECT photo_id FROM album_photo WHERE album_id=?)", Box::new(album), &mut sql);
        }
        if let Some(kind) = filter.kind {
            add(" AND p.kind = ?", Box::new(kind.as_str()), &mut sql);
        }
        if filter.favorites {
            sql.push_str(" AND p.favorite=1");
        }
        // Every word must be found somewhere: in the name, the camera, the
        // place, or the name of an album the photo is in.
        for word in filter.text.split_whitespace() {
            let pattern = format!("%{}%", word.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            add(
                " AND (p.name LIKE ? ESCAPE '\\' OR p.camera LIKE ? ESCAPE '\\' OR p.place LIKE ? ESCAPE '\\' OR p.id IN (SELECT ap.photo_id FROM album_photo ap JOIN album a ON a.id=ap.album_id WHERE a.name LIKE ? ESCAPE '\\'))",
                Box::new(pattern),
                &mut sql,
            );
        }
        sql.push_str(" ORDER BY p.taken DESC, p.name DESC, p.id DESC");
        if filter.limit > 0 {
            sql.push_str(&format!(" LIMIT {} OFFSET {}", filter.limit, filter.offset));
        }
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())), to_photo)?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn photo(&self, id: i64) -> Result<Option<Photo>> {
        Ok(self
            .conn
            .query_row(&format!("SELECT {COLUMNS} FROM photo p WHERE p.id=?1 AND p.missing=0"), params![id], to_photo)
            .optional()?)
    }

    /// How many photos and videos are in the library, hidden ones aside.
    pub fn count(&self) -> Result<u32> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM photo WHERE missing=0 AND hidden=0", [], |r| r.get(0))?)
    }

    // ----- backup -----

    /// Keeps a server to back up to. The password is not kept here.
    pub fn add_backup_target(&self, url: &str, user: &str) -> Result<Target> {
        let url = crate::backup::check_address(url)?.to_string();
        let url = url.trim_end_matches('/').to_string();
        if user.trim().is_empty() {
            return Err(Error::Other("a user name is needed".into()));
        }
        self.conn.execute("INSERT INTO backup_target(url, user) VALUES (?1, ?2)", params![url, user.trim()]).map_err(|e| {
            match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::ConstraintViolation) => Error::Other("that server is already set up".into()),
                _ => e.into(),
            }
        })?;
        Ok(Target { id: self.conn.last_insert_rowid(), url, user: user.trim().to_string() })
    }

    pub fn backup_targets(&self) -> Result<Vec<Target>> {
        let mut st = self.conn.prepare("SELECT id, url, user FROM backup_target ORDER BY id")?;
        let rows = st.query_map([], |r| Ok(Target { id: r.get(0)?, url: r.get(1)?, user: r.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Forgets a server and what was sent to it. Nothing on the server is
    /// touched.
    pub fn remove_backup_target(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM backed_up WHERE target_id=?1", params![id])?;
        self.conn.execute("DELETE FROM backup_target WHERE id=?1", params![id])?;
        Ok(())
    }

    /// Photos in the library that this server does not have, oldest first.
    /// Hidden photos are backed up too.
    pub fn not_backed_up(&self, target: i64) -> Result<Vec<Photo>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM photo p WHERE p.missing=0
             AND p.hash NOT IN (SELECT hash FROM backed_up WHERE target_id=?1) ORDER BY p.taken, p.id"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params![target], to_photo)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many of the library's photos this server has.
    pub fn backed_up_count(&self, target: i64) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM photo p WHERE p.missing=0 AND p.hash IN (SELECT hash FROM backed_up WHERE target_id=?1)",
            params![target],
            |r| r.get(0),
        )?)
    }

    pub(crate) fn mark_backed_up(&self, target: i64, hash: &str, remote: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO backed_up(target_id, hash, remote) VALUES (?1,?2,?3)", params![target, hash, remote])?;
        Ok(())
    }

    /// Whether the library has, or once had, a file with this fingerprint.
    pub(crate) fn knows(&self, hash: &str) -> Result<bool> {
        Ok(self.conn.prepare("SELECT 1 FROM photo WHERE hash=?1")?.exists(params![hash])?)
    }

    /// Each place photos were taken, the one with most photos first:
    /// (place, how many, the newest photo there).
    pub fn places(&self) -> Result<Vec<(String, u32, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT place, COUNT(*), (SELECT q.id FROM photo q WHERE q.place=p.place AND q.missing=0 AND q.hidden=0
                                      ORDER BY q.taken DESC, q.id DESC LIMIT 1)
             FROM photo p WHERE missing=0 AND hidden=0 AND place<>'' GROUP BY place ORDER BY COUNT(*) DESC, place",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Gives a place name to photos that have coordinates but were recorded
    /// before the engine knew place names. Returns how many it named.
    pub(crate) fn name_places(&self) -> Result<u32> {
        let mut st = self.conn.prepare("SELECT id, lat, lon FROM photo WHERE place='' AND lat IS NOT NULL AND lon IS NOT NULL")?;
        let rows: Vec<(i64, f64, f64)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut named = 0;
        for (id, lat, lon) in rows {
            if let Some(place) = crate::place::name(lat, lon) {
                self.conn.execute("UPDATE photo SET place=?2 WHERE id=?1", params![id, place])?;
                named += 1;
            }
        }
        Ok(named)
    }

    /// Each year that has photos, newest first: (year, how many, a photo
    /// to show for it).
    pub fn years(&self) -> Result<Vec<(i32, u32, i64)>> {
        Ok(self.spans(None)?.into_iter().map(|(y, _, n, cover)| (y, n, cover)).collect())
    }

    /// Each month of a year that has photos, newest first: (month, how
    /// many, a photo to show for it).
    pub fn months(&self, year: i32) -> Result<Vec<(u32, u32, i64)>> {
        Ok(self.spans(Some(year))?.into_iter().map(|(_, m, n, cover)| (m, n, cover)).collect())
    }

    /// Counts by year, or by month within one year. The cover is a
    /// favourite when there is one, otherwise the newest.
    fn spans(&self, year: Option<i32>) -> Result<Vec<(i32, u32, u32, i64)>> {
        let mut st = self.conn.prepare(
            "SELECT taken, id, favorite FROM photo WHERE missing=0 AND hidden=0 ORDER BY taken DESC, id DESC",
        )?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, bool>(2)?)))?;
        let mut out: Vec<(i32, u32, u32, i64, bool)> = Vec::new();
        for row in rows {
            let (taken, id, favorite) = row?;
            let day = day_of(taken);
            if year.map(|y| y != day.year()).unwrap_or(false) {
                continue;
            }
            let key = (day.year(), if year.is_some() { day.month() } else { 0 });
            match out.last_mut() {
                Some(last) if (last.0, last.1) == key => {
                    last.2 += 1;
                    if favorite && !last.4 {
                        last.3 = id;
                        last.4 = true;
                    }
                }
                _ => out.push((key.0, key.1, 1, id, favorite)),
            }
        }
        Ok(out.into_iter().map(|(y, m, n, cover, _)| (y, m, n, cover)).collect())
    }

    /// Photos taken on this day of the year in earlier years, most recent
    /// year first.
    pub fn memories(&self, today: NaiveDate) -> Result<Vec<Memory>> {
        let mut out = Vec::new();
        let mut years = self.years()?;
        years.retain(|(y, _, _)| *y < today.year());
        for (year, _, _) in years {
            // The 29th of February is remembered on the 28th in other years.
            let Some(day) = NaiveDate::from_ymd_opt(year, today.month(), today.day())
                .or_else(|| NaiveDate::from_ymd_opt(year, today.month(), 28))
            else {
                continue;
            };
            let photos = self.photos(&Filter { from: Some(day), to: Some(day), ..Filter::default() })?;
            if !photos.is_empty() {
                out.push(Memory { year, years_ago: today.year() - year, photos });
            }
        }
        Ok(out)
    }

    /// Photos grouped into events: a new one starts after a gap of more
    /// than `gap_hours` with no photos. Newest first.
    pub fn events(&self, filter: &Filter, gap_hours: u32) -> Result<Vec<Event>> {
        let photos = self.photos(&Filter { limit: 0, offset: 0, ..filter.clone() })?;
        let gap = gap_hours.max(1) as i64 * 3600;
        let mut groups: Vec<Vec<&Photo>> = Vec::new();
        for photo in &photos {
            match groups.last_mut() {
                // Newest first, so the one before in the list was taken later.
                Some(group) if group.last().map(|l| l.taken - photo.taken <= gap).unwrap_or(false) => group.push(photo),
                _ => groups.push(vec![photo]),
            }
        }
        Ok(groups
            .into_iter()
            .map(|group| {
                let mut covers: Vec<&&Photo> = group.iter().collect();
                covers.sort_by_key(|p| !p.favorite);
                Event {
                    first: group.last().map(|p| p.day()).unwrap_or_default(),
                    last: group.first().map(|p| p.day()).unwrap_or_default(),
                    count: group.len() as u32,
                    covers: covers.into_iter().take(6).map(|p| p.id).collect(),
                }
            })
            .collect())
    }

    /// Files that are copies of one another: each group is two or more
    /// photos with the same fingerprint.
    pub fn duplicates(&self) -> Result<Vec<Vec<Photo>>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM photo p WHERE p.missing=0 AND p.hash IN
               (SELECT hash FROM photo WHERE missing=0 GROUP BY hash HAVING COUNT(*) > 1)
             ORDER BY p.hash, p.path"
        ))?;
        let rows = st.query_map([], to_photo)?;
        let mut out: Vec<Vec<Photo>> = Vec::new();
        for row in rows {
            let photo = row?;
            match out.last_mut() {
                Some(group) if group[0].hash == photo.hash => group.push(photo),
                _ => out.push(vec![photo]),
            }
        }
        Ok(out)
    }

    // ----- marks -----

    pub fn set_favorite(&self, id: i64, favorite: bool) -> Result<()> {
        self.conn.execute("UPDATE photo SET favorite=?2 WHERE id=?1", params![id, favorite])?;
        Ok(())
    }

    /// Hides a photo from the library's lists, or shows it again. The file
    /// is not touched.
    pub fn set_hidden(&self, id: i64, hidden: bool) -> Result<()> {
        self.conn.execute("UPDATE photo SET hidden=?2 WHERE id=?1", params![id, hidden])?;
        Ok(())
    }

    // ----- albums -----

    pub fn albums(&self) -> Result<Vec<Album>> {
        let mut st = self.conn.prepare(
            "SELECT a.id, a.name,
                    (SELECT COUNT(*) FROM album_photo ap JOIN photo p ON p.id=ap.photo_id
                      WHERE ap.album_id=a.id AND p.missing=0 AND p.hidden=0),
                    (SELECT p.id FROM album_photo ap JOIN photo p ON p.id=ap.photo_id
                      WHERE ap.album_id=a.id AND p.missing=0 AND p.hidden=0
                      ORDER BY p.favorite DESC, p.taken DESC LIMIT 1)
             FROM album a ORDER BY a.name COLLATE NOCASE",
        )?;
        let rows = st.query_map([], |r| Ok(Album { id: r.get(0)?, name: r.get(1)?, count: r.get(2)?, cover: r.get(3)? }))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    fn checked_name(name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Other("give the album a name".into()));
        }
        if name.chars().count() > 200 || name.chars().any(|c| c.is_control()) {
            return Err(Error::Other("that name cannot be used for an album".into()));
        }
        Ok(name.to_string())
    }

    fn name_taken(&self, name: &str, except: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM album WHERE name=?1 COLLATE NOCASE AND id<>?2", params![name, except], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// The albums a photo is in.
    pub fn albums_of(&self, photo: i64) -> Result<Vec<i64>> {
        let mut st = self.conn.prepare("SELECT album_id FROM album_photo WHERE photo_id=?1 ORDER BY album_id")?;
        let rows = st.query_map(params![photo], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_album(&self, name: &str) -> Result<Album> {
        let name = Self::checked_name(name)?;
        if self.name_taken(&name, 0)? {
            return Err(Error::Other(format!("there is already an album called {name}")));
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        self.conn.execute("INSERT INTO album(name, created) VALUES (?1, ?2)", params![name, now])?;
        Ok(Album { id: self.conn.last_insert_rowid(), name, count: 0, cover: None })
    }

    pub fn rename_album(&self, id: i64, name: &str) -> Result<()> {
        let name = Self::checked_name(name)?;
        if self.name_taken(&name, id)? {
            return Err(Error::Other(format!("there is already an album called {name}")));
        }
        self.conn.execute("UPDATE album SET name=?2 WHERE id=?1", params![id, name])?;
        Ok(())
    }

    /// Deletes an album. Its photos stay in the library and on disk.
    pub fn delete_album(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM album_photo WHERE album_id=?1", params![id])?;
        self.conn.execute("DELETE FROM album WHERE id=?1", params![id])?;
        Ok(())
    }

    /// Puts photos in an album; ones already in it are left as they are.
    pub fn add_to_album(&self, album: i64, photos: &[i64]) -> Result<()> {
        let known: Option<i64> = self.conn.query_row("SELECT id FROM album WHERE id=?1", params![album], |r| r.get(0)).optional()?;
        if known.is_none() {
            return Err(Error::Other("that album is no longer there".into()));
        }
        self.in_one_go(|| {
            for id in photos {
                self.conn.execute(
                    "INSERT OR IGNORE INTO album_photo(album_id, photo_id) SELECT ?1, id FROM photo WHERE id=?2",
                    params![album, id],
                )?;
            }
            Ok(())
        })
    }

    pub fn remove_from_album(&self, album: i64, photos: &[i64]) -> Result<()> {
        self.in_one_go(|| {
            for id in photos {
                self.conn.execute("DELETE FROM album_photo WHERE album_id=?1 AND photo_id=?2", params![album, id])?;
            }
            Ok(())
        })
    }
}
