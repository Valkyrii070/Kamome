//! A command-line tool for trying the library by hand.
//!
//!   kamome-cli add <folder>          add a folder to the library
//!   kamome-cli folders
//!   kamome-cli scan                  look for new, changed and missing photos
//!   kamome-cli years
//!   kamome-cli months <year>
//!   kamome-cli list [YYYY[-MM[-DD]]] [words to search for]
//!   kamome-cli events [YYYY]
//!   kamome-cli memories [YYYY-MM-DD]
//!   kamome-cli albums
//!   kamome-cli album-new <name>
//!   kamome-cli album-add <album> <photo number>...
//!   kamome-cli favorite <photo number>
//!   kamome-cli duplicates
//!   kamome-cli thumbs                make thumbnails for the grid
//!
//! The library is kept in ~/.local/share/kamome/kamome.db and thumbnails
//! in ~/.cache/kamome (KAMOME_DB and KAMOME_CACHE change that).

use chrono::{Local, NaiveDate};
use kamome_engine::{scan, thumbnail, Error, Filter, Kind, Photo, Store};
use std::path::{Path, PathBuf};

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
}

fn show(p: &Photo) {
    let when = chrono::DateTime::from_timestamp(p.taken, 0).map(|t| t.format("%a %b %e %Y %H:%M").to_string()).unwrap_or_default();
    let size = if p.width > 0 { format!("{}x{}", p.width, p.height) } else { String::new() };
    let mark = if p.favorite { " *" } else { "" };
    let kind = if p.kind == Kind::Video { " (video)" } else { "" };
    let sure = if p.taken_from == "file" { " (file date)" } else { "" };
    let place = if p.place.is_empty() { String::new() } else { format!("  [{}]", p.place) };
    println!("{:>5}  {when}{sure}  {:<28} {size:<11} {}{kind}{mark}{place}", p.id, p.name, p.camera);
}

/// A year, a month or a day, as the first and last day it covers.
fn span(text: &str) -> Option<(NaiveDate, NaiveDate)> {
    let parts: Vec<u32> = text.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [y] => Some((NaiveDate::from_ymd_opt(*y as i32, 1, 1)?, NaiveDate::from_ymd_opt(*y as i32, 12, 31)?)),
        [y, m] => {
            let first = NaiveDate::from_ymd_opt(*y as i32, *m, 1)?;
            let next = if *m == 12 { NaiveDate::from_ymd_opt(*y as i32 + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(*y as i32, m + 1, 1)? };
            Some((first, next.pred_opt()?))
        }
        [y, m, d] => NaiveDate::from_ymd_opt(*y as i32, *m, *d).map(|day| (day, day)),
        _ => None,
    }
}

fn run() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let db = std::env::var_os("KAMOME_DB").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share/kamome/kamome.db"));
    let cache = std::env::var_os("KAMOME_CACHE").map(PathBuf::from).unwrap_or_else(|| home().join(".cache/kamome"));
    let store = Store::open(&db)?;
    let number = |text: &String| text.parse::<i64>().map_err(|_| Error::Other("give the photo's number, shown by: kamome-cli list".into()));
    match args.first().map(|s| s.as_str()) {
        Some("add") if args.len() == 2 => {
            let folder = store.add_folder(&PathBuf::from(&args[1]))?;
            println!("Added {}. Find its photos with: kamome-cli scan", folder.path);
        }
        Some("folders") => {
            for f in store.folders()? {
                println!("{}", f.path);
            }
        }
        Some("scan") => {
            let r = scan(&store, |n| {
                if n % 500 == 0 {
                    eprintln!("{n} files looked at…");
                }
            })?;
            println!("{} new, {} changed, {} unchanged, {} gone from their folder, {} could not be read", r.added, r.changed, r.unchanged, r.missing, r.unreadable);
            println!("{} photos and videos in the library", store.count()?);
        }
        Some("years") => {
            for (year, count, _) in store.years()? {
                println!("{year}  {count}");
            }
        }
        Some("months") if args.len() == 2 => {
            let year = args[1].parse().map_err(|_| Error::Other("give a year".into()))?;
            for (month, count, _) in store.months(year)? {
                println!("{year}-{month:02}  {count}");
            }
        }
        Some("list") => {
            let mut filter = Filter::default();
            let mut words = &args[1..];
            if let Some((from, to)) = words.first().and_then(|w| span(w)) {
                filter.from = Some(from);
                filter.to = Some(to);
                words = &words[1..];
            }
            filter.text = words.join(" ");
            let found = store.photos(&filter)?;
            for p in &found {
                show(p);
            }
            println!("{} found", found.len());
        }
        Some("events") => {
            let mut filter = Filter::default();
            if let Some((from, to)) = args.get(1).and_then(|w| span(w)) {
                filter.from = Some(from);
                filter.to = Some(to);
            }
            for e in store.events(&filter, 8)? {
                let days = if e.first == e.last { e.first.format("%b %e %Y").to_string() } else { format!("{} to {}", e.first.format("%b %e"), e.last.format("%b %e %Y")) };
                println!("{days:<26} {} {}", e.count, if e.count == 1 { "photo" } else { "photos" });
            }
        }
        Some("memories") => {
            let today = args.get(1).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or_else(|| Local::now().date_naive());
            for m in store.memories(today)? {
                println!("{} ({} {} ago): {} photos", m.year, m.years_ago, if m.years_ago == 1 { "year" } else { "years" }, m.photos.len());
            }
        }
        Some("places") => {
            for (place, count, _) in store.places()? {
                println!("{count:>6}  {place}");
            }
        }
        Some("sources") => {
            for source in kamome_engine::import::sources(&kamome_engine::import::usual_places()) {
                println!("{}  {}", source.name, source.path.display());
            }
        }
        Some("import") if args.len() == 3 => {
            let report = kamome_engine::import(&store, Path::new(&args[1]), Path::new(&args[2]), |_, _| {})?;
            println!("{} copied, {} already in the library, {} failed", report.copied, report.already, report.failed);
        }
        Some("backup-add") if args.len() == 3 => {
            let target = store.add_backup_target(&args[1], &args[2])?;
            println!("backup {} set up: {} as {}", target.id, target.url, target.user);
        }
        Some("backup-list") => {
            for target in store.backup_targets()? {
                let (have, waiting) = (store.backed_up_count(target.id)?, store.not_backed_up(target.id)?.len());
                println!("{:>3}  {} as {}: {have} backed up, {waiting} waiting", target.id, target.url, target.user);
            }
        }
        Some("backup") => {
            for target in store.backup_targets()? {
                // The password is typed here each time and kept nowhere.
                let password = rpassword::prompt_password(format!("Password for {} at {}: ", target.user, target.url))
                    .map_err(|e| Error::Other(e.to_string()))?;
                let report = kamome_engine::backup(&store, &target, &password, |_, _| true)?;
                println!("{}: {} sent, {} already there, {} failed", target.url, report.sent, report.already, report.failed);
                if let Some(why) = report.stopped {
                    println!("  stopped early: {why}");
                }
            }
        }
        Some("albums") => {
            for a in store.albums()? {
                println!("{:<30} {} photos", a.name, a.count);
            }
        }
        Some("album-new") if args.len() >= 2 => {
            let album = store.create_album(&args[1..].join(" "))?;
            println!("Made the album {}", album.name);
        }
        Some("album-add") if args.len() >= 3 => {
            let album = store
                .albums()?
                .into_iter()
                .find(|a| a.name.eq_ignore_ascii_case(&args[1]))
                .ok_or_else(|| Error::Other("there is no album with that name; see: kamome-cli albums".into()))?;
            let ids = args[2..].iter().map(number).collect::<Result<Vec<_>, _>>()?;
            store.add_to_album(album.id, &ids)?;
            println!("Added to {}", album.name);
        }
        Some("favorite") if args.len() == 2 => {
            store.set_favorite(number(&args[1])?, true)?;
            println!("Marked as a favourite");
        }
        Some("duplicates") => {
            for group in store.duplicates()? {
                println!("The same photo:");
                for p in group {
                    println!("  {}", p.path);
                }
            }
        }
        Some("thumbs") => {
            let (mut made, mut skipped, mut failed) = (0, 0, 0);
            for p in store.photos(&Filter::default())? {
                match thumbnail(&cache, &p, 512) {
                    Ok(_) => made += 1,
                    Err(Error::Unsupported(_)) => skipped += 1,
                    Err(e) => {
                        failed += 1;
                        eprintln!("{e}");
                    }
                }
            }
            println!("{made} thumbnails ready in {}; {skipped} cannot be shown here; {failed} failed", cache.display());
        }
        _ => {
            eprintln!("usage:\n  kamome-cli add <folder>\n  kamome-cli folders\n  kamome-cli scan\n  kamome-cli years\n  kamome-cli months <year>\n  kamome-cli list [YYYY[-MM[-DD]]] [words]\n  kamome-cli events [YYYY]\n  kamome-cli memories [YYYY-MM-DD]\n  kamome-cli places\n  kamome-cli sources\n  kamome-cli import <from folder> <into library folder>\n  kamome-cli backup-add <https address> <user>\n  kamome-cli backup-list\n  kamome-cli backup\n  kamome-cli albums\n  kamome-cli album-new <name>\n  kamome-cli album-add <album> <photo number>...\n  kamome-cli favorite <photo number>\n  kamome-cli duplicates\n  kamome-cli thumbs");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn main() {
    // Piped into something that stops reading early (`| head`), end
    // quietly, not with an error about the pipe.
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.to_string().contains("Broken pipe") {
            std::process::exit(0);
        }
        usual(info);
    }));
    if let Err(e) = run() {
        eprintln!("kamome: {e}");
        std::process::exit(1);
    }
}
