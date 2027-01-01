//! Kamome: photos for GNOME.
//!
//! The window is a sidebar (import, the year island, the library's parts,
//! albums, backup) beside the photos. Everything it knows comes from the
//! engine; thumbnails, scans, imports and backups run in the background.

mod dialogs;
mod secrets;
mod viewer;
mod worker;

use adw::prelude::*;
use chrono::{Datelike, NaiveDate};
use gtk::{gdk, gio, glib};
use kamome_engine::{scan, Filter, Kind, Photo, Store};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

const APP_ID: &str = "io.github.valkyrii070.Kamome";
/// The side of a square thumbnail in the grid, and the size thumbnails are
/// made at (twice that, for sharp screens).
const TILE: i32 = 148;
const THUMB: u32 = 320;
/// How many photos are put in the grid at a time; more come as you scroll.
const CHUNK: u32 = 240;

fn chunk() -> u32 {
    // A smaller lot can be asked for when testing with a small library.
    std::env::var("KAMOME_TEST_CHUNK").ok().and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or(CHUNK)
}
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const LONG_MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// What part of the library is being looked at.
#[derive(Clone, PartialEq)]
pub enum Scope {
    Library,
    Month(i32, u32),
    Days(NaiveDate, NaiveDate),
    Memories,
    Favourites,
    Album(i64, String),
    Search(String),
}

/// How the whole library is laid out.
#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Years,
    Months,
    Events,
    All,
}

pub struct State {
    pub scope: Scope,
    pub view: View,
    /// The year the island shows.
    pub year: i32,
    /// The photos in the grid, in order: what the viewer steps through.
    pub list: Vec<Photo>,
    /// Where the viewer is in `list`.
    pub index: usize,
    /// How many photos of this scope have been fetched.
    loaded: u32,
    more: bool,
    /// The last day's grid, to carry on filling when more photos come.
    last_day: Option<(NaiveDate, gtk::FlowBox)>,
    /// Something changed while a photo was open: redraw on the way back.
    pub dirty: bool,
}

pub struct Ui {
    pub db: PathBuf,
    pub store: Store,
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub thumbs: worker::Thumbs,
    pub state: RefCell<State>,
    /// "grid" or "photo".
    pub pages: gtk::Stack,
    split: adw::OverlaySplitView,
    title: gtk::Label,
    subtitle: gtk::Label,
    switcher: gtk::Box,
    low_switcher: gtk::Box,
    side: gtk::Box,
    view_buttons: Vec<(View, gtk::ToggleButton)>,
    search: gtk::SearchEntry,
    scroller: gtk::ScrolledWindow,
    content: gtk::Box,
    year_label: gtk::Label,
    year_count: gtk::Label,
    month_buttons: Vec<gtk::Button>,
    nav: gtk::Box,
    albums: gtk::Box,
    pub backup_line: gtk::Label,
    busy: gtk::Label,
    pub viewer: viewer::Viewer,
    setting_up: Cell<bool>,
}

pub fn today() -> NaiveDate {
    std::env::var("KAMOME_TEST_TODAY")
        .ok()
        .and_then(|t| NaiveDate::parse_from_str(&t, "%Y-%m-%d").ok())
        .unwrap_or_else(|| chrono::Local::now().date_naive())
}

/// 2480 as "2,480".
pub fn count(n: u32) -> String {
    let digits = n.to_string();
    let groups: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).unwrap_or("")).collect();
    groups.join(",")
}

pub fn plural(n: u32, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// "Today", "Yesterday" or "Fri, Dec 18", with the year when it is not
/// this one.
pub fn day_name(day: NaiveDate) -> String {
    let now = today();
    if day == now {
        "Today".into()
    } else if Some(day) == now.pred_opt() {
        "Yesterday".into()
    } else if day.year() == now.year() {
        day.format("%a, %b %-d").to_string()
    } else {
        day.format("%a, %b %-d, %Y").to_string()
    }
}

pub fn toast(ui: &Ui, text: &str) {
    // The engine's messages start small; a toast is a sentence.
    let mut letters = text.chars();
    let text = match letters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + letters.as_str(),
        None => String::new(),
    };
    ui.toasts.add_toast(adw::Toast::new(&text));
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

// ----- tiles and cards -----

/// A picture that fills a box of a fixed size, cropped to fit. The box
/// sets the size; the picture lies over it, so a large image cannot push
/// the tile wider.
fn picture_box(ui: &Rc<Ui>, photo: &Photo, width: i32, height: i32, size: u32) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
    base.set_size_request(width, height);
    base.add_css_class("kamome-blank");
    overlay.set_child(Some(&base));
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    overlay.add_overlay(&picture);
    let weak = picture.downgrade();
    let blank = base.downgrade();
    ui.thumbs.request(photo, size, move |file| match (weak.upgrade(), file) {
        (Some(picture), Some(file)) => picture.set_filename(Some(file)),
        (_, None) => {
            if let Some(base) = blank.upgrade() {
                base.add_css_class("kamome-broken");
            }
        }
        _ => {}
    });
    overlay
}

/// One photo in the grid.
fn tile(ui: &Rc<Ui>, photo: &Photo, index: usize) -> gtk::Button {
    let overlay = picture_box(ui, photo, TILE, TILE, THUMB);
    if photo.favorite {
        let heart = gtk::Image::from_icon_name("emote-love-symbolic");
        heart.add_css_class("kamome-badge");
        heart.set_halign(gtk::Align::Start);
        heart.set_valign(gtk::Align::End);
        overlay.add_overlay(&heart);
    }
    if photo.kind == Kind::Video {
        let play = gtk::Image::from_icon_name("media-playback-start-symbolic");
        play.add_css_class("kamome-badge");
        play.set_halign(gtk::Align::End);
        play.set_valign(gtk::Align::End);
        overlay.add_overlay(&play);
    }
    let button = gtk::Button::builder().child(&overlay).tooltip_text(&photo.name).build();
    button.add_css_class("kamome-tile");
    button.set_overflow(gtk::Overflow::Hidden);
    let ui = ui.clone();
    button.connect_clicked(move |_| viewer::open(&ui, index));
    button
}

/// A large picture with a label on it: a year, a month, an album, a memory.
fn card(ui: &Rc<Ui>, cover: Option<&Photo>, width: i32, height: i32, title: &str, detail: &str, go: impl Fn(&Rc<Ui>) + 'static) -> gtk::Button {
    let overlay = match cover {
        Some(photo) => picture_box(ui, photo, width, height, 1024),
        None => {
            let overlay = gtk::Overlay::new();
            let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
            base.set_size_request(width, height);
            base.add_css_class("kamome-blank");
            overlay.set_child(Some(&base));
            overlay
        }
    };
    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chip.add_css_class("kamome-chip");
    chip.set_halign(gtk::Align::Start);
    chip.set_valign(gtk::Align::End);
    let name = gtk::Label::new(Some(title));
    name.add_css_class("kamome-chip-title");
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    chip.append(&name);
    if !detail.is_empty() {
        let more = gtk::Label::new(Some(detail));
        more.add_css_class("kamome-small");
        chip.append(&more);
    }
    overlay.add_overlay(&chip);
    let button = gtk::Button::builder().child(&overlay).build();
    button.add_css_class("kamome-card");
    button.set_overflow(gtk::Overflow::Hidden);
    let ui = ui.clone();
    // The view is rebuilt once this click is over, not from inside it.
    button.connect_clicked(move |_| {
        let ui = ui.clone();
        go(&ui);
    });
    button
}

fn flow() -> gtk::FlowBox {
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_homogeneous(true);
    flow.set_min_children_per_line(2);
    flow.set_max_children_per_line(60);
    flow.set_column_spacing(4);
    flow.set_row_spacing(4);
    flow.set_halign(gtk::Align::Start);
    flow.set_valign(gtk::Align::Start);
    flow
}

fn heading(title: &str, detail: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("kamome-heading");
    let name = gtk::Label::new(Some(title));
    name.add_css_class("kamome-heading-title");
    row.append(&name);
    let more = gtk::Label::new(Some(detail));
    more.add_css_class("kamome-small");
    more.set_ellipsize(gtk::pango::EllipsizeMode::End);
    row.append(&more);
    row
}

// ----- moving around -----

/// Shows another part of the library. Safe to call from a click on
/// something the new view will remove: the change happens once the click
/// is over.
pub fn go(ui: &Rc<Ui>, scope: Scope) {
    {
        let mut state = ui.state.borrow_mut();
        if let Scope::Month(year, _) = scope {
            state.year = year;
        }
        state.scope = scope;
    }
    later(ui);
}

fn set_view(ui: &Rc<Ui>, view: View) {
    ui.state.borrow_mut().view = view;
    go(ui, Scope::Library);
}

pub fn later(ui: &Rc<Ui>) {
    let ui = ui.clone();
    glib::idle_add_local_once(move || refresh(&ui));
}

fn filter_for(scope: &Scope) -> Filter {
    match scope {
        Scope::Month(year, month) => {
            let first = NaiveDate::from_ymd_opt(*year, *month, 1).unwrap_or_default();
            let next = if *month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(*year, month + 1, 1) };
            Filter { from: Some(first), to: next.and_then(|d| d.pred_opt()), ..Filter::default() }
        }
        Scope::Days(from, to) => Filter { from: Some(*from), to: Some(*to), ..Filter::default() },
        Scope::Favourites => Filter { favorites: true, ..Filter::default() },
        Scope::Album(id, _) => Filter { album: Some(*id), ..Filter::default() },
        Scope::Search(text) => Filter { text: text.clone(), ..Filter::default() },
        Scope::Library | Scope::Memories => Filter::default(),
    }
}

/// Redraws the sidebar and the photos from the library as it is now.
pub fn refresh(ui: &Rc<Ui>) {
    ui.thumbs.forget();
    clear(&ui.content);
    ui.scroller.vadjustment().set_value(0.0);
    {
        let mut state = ui.state.borrow_mut();
        state.list.clear();
        state.loaded = 0;
        state.more = false;
        state.last_day = None;
        state.dirty = false;
    }
    sidebar(ui);
    let folders = ui.store.folders().unwrap_or_default();
    let (scope, view) = {
        let state = ui.state.borrow();
        (state.scope.clone(), state.view)
    };
    let switching = scope == Scope::Library && !folders.is_empty();
    ui.switcher.set_visible(switching && !ui.split.is_collapsed());
    ui.low_switcher.set_visible(switching && ui.split.is_collapsed());
    ui.setting_up.set(true);
    for (which, button) in &ui.view_buttons {
        button.set_active(*which == view);
    }
    ui.setting_up.set(false);
    if folders.is_empty() {
        ui.title.set_text("Kamome");
        ui.subtitle.set_text("");
        welcome(ui);
        return;
    }
    let total = ui.store.count().unwrap_or(0);
    match &scope {
        Scope::Library => {
            ui.title.set_text("Library");
            match view {
                View::Years => years(ui),
                View::Months => months(ui),
                View::Events => events(ui),
                View::All => {
                    ui.subtitle.set_text(&plural(total, "photo", "photos"));
                    for_you(ui);
                    more(ui);
                }
            }
            if total == 0 {
                empty(ui, "No photos yet", "Nothing was found in your folders. Import from a phone, or add another folder from the menu.");
            }
        }
        Scope::Memories => memories(ui),
        other => {
            let (title, none) = match other {
                Scope::Month(year, month) => (format!("{} {year}", LONG_MONTHS[(*month as usize - 1).min(11)]), "No photos this month"),
                Scope::Days(from, to) if from == to => (day_name(*from), "No photos that day"),
                Scope::Days(from, to) => (format!("{} to {}", day_name(*from), day_name(*to)), "No photos then"),
                Scope::Favourites => ("Favourites".to_string(), "No favourites yet"),
                Scope::Album(_, name) => (name.clone(), "This album is empty"),
                Scope::Search(text) => (format!("\u{201c}{text}\u{201d}"), "Nothing found"),
                _ => (String::new(), ""),
            };
            ui.title.set_text(&title);
            more(ui);
            let shown = ui.state.borrow().list.len();
            if shown == 0 {
                ui.subtitle.set_text("");
                let hint = match other {
                    Scope::Favourites => "Open a photo and press the heart to keep it here.",
                    Scope::Album(..) => "Open a photo and use the album button to add it.",
                    Scope::Search(_) => "Search looks at file names, cameras, places and album names. It does not guess what is in a picture.",
                    _ => "",
                };
                empty(ui, none, hint);
            }
        }
    }
}

fn empty(ui: &Rc<Ui>, title: &str, hint: &str) {
    let page = adw::StatusPage::builder().title(title).description(hint).icon_name("image-x-generic-symbolic").vexpand(true).build();
    ui.content.append(&page);
}

/// Adds the next lot of photos to the grid, a heading for each new day.
fn more(ui: &Rc<Ui>) {
    let (scope, offset) = {
        let state = ui.state.borrow();
        (state.scope.clone(), state.loaded)
    };
    let filter = Filter { limit: chunk(), offset, ..filter_for(&scope) };
    let photos = match ui.store.photos(&filter) {
        Ok(photos) => photos,
        Err(e) => {
            toast(ui, &e.to_string());
            return;
        }
    };
    let fetched = photos.len() as u32;
    let mut index = ui.state.borrow().list.len();
    let mut last = ui.state.borrow_mut().last_day.take();
    let mut n = 0;
    while n < photos.len() {
        let day = photos[n].day();
        let end = photos[n..].iter().position(|p| p.day() != day).map(|i| n + i).unwrap_or(photos.len());
        let grid = match &last {
            Some((shown, grid)) if *shown == day => grid.clone(),
            _ => {
                // Where most of the day's photos were taken, if anywhere.
                let mut places: Vec<&str> = photos[n..end].iter().map(|p| p.place.as_str()).filter(|p| !p.is_empty()).collect();
                places.sort_unstable();
                let place = places.chunk_by(|a, b| a == b).max_by_key(|run| run.len()).map(|run| run[0]).unwrap_or("");
                let detail = if day_name(day) == "Today" || day_name(day) == "Yesterday" {
                    let date = day.format("%a, %b %-d").to_string();
                    if place.is_empty() { date } else { format!("{date} · {place}") }
                } else {
                    place.to_string()
                };
                ui.content.append(&heading(&day_name(day), &detail));
                let grid = flow();
                ui.content.append(&grid);
                grid
            }
        };
        for photo in &photos[n..end] {
            grid.append(&tile(ui, photo, index));
            index += 1;
        }
        last = Some((day, grid));
        n = end;
    }
    let mut state = ui.state.borrow_mut();
    state.list.extend(photos);
    state.loaded += fetched;
    state.more = fetched == chunk();
    state.last_day = last;
    let shown = state.list.len() as u32;
    if !matches!(state.scope, Scope::Library) && shown > 0 {
        let text = if state.more { format!("{}+ photos", count(shown)) } else { plural(shown, "photo", "photos") };
        ui.subtitle.set_text(&text);
    }
}

/// "For you": what was taken on this day in earlier years.
fn for_you(ui: &Rc<Ui>) {
    let memories = ui.store.memories(today()).unwrap_or_default();
    if memories.is_empty() {
        return;
    }
    ui.content.append(&heading("For you", "On this day in earlier years"));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for memory in memories.iter().take(3) {
        let title = if memory.years_ago == 1 { "One year ago".to_string() } else { format!("{} years ago", memory.years_ago) };
        let detail = plural(memory.photos.len() as u32, "photo", "photos");
        row.append(&card(ui, memory.photos.first(), 260, 120, &title, &detail, |ui| go(ui, Scope::Memories)));
    }
    // In a narrow window the row scrolls sideways rather than widening it.
    let scroll = gtk::ScrolledWindow::builder().child(&row).vscrollbar_policy(gtk::PolicyType::Never).build();
    ui.content.append(&scroll);
}

fn memories(ui: &Rc<Ui>) {
    ui.title.set_text("Memories");
    let memories = ui.store.memories(today()).unwrap_or_default();
    ui.subtitle.set_text(&if memories.is_empty() { String::new() } else { format!("{} for you", memories.len()) });
    if memories.is_empty() {
        empty(ui, "No memories today", "Photos taken on this day in earlier years show up here. They are found on this computer; nothing is sent anywhere.");
        return;
    }
    let mut index = 0;
    for memory in memories {
        let title = if memory.years_ago == 1 { "One year ago".to_string() } else { format!("{} years ago", memory.years_ago) };
        let day = memory.photos.first().map(|p| p.day().format("%a, %b %-d, %Y").to_string()).unwrap_or_default();
        ui.content.append(&heading(&title, &day));
        let grid = flow();
        for photo in &memory.photos {
            grid.append(&tile(ui, photo, index));
            index += 1;
        }
        ui.content.append(&grid);
        ui.state.borrow_mut().list.extend(memory.photos);
    }
}

fn years(ui: &Rc<Ui>) {
    let years = ui.store.years().unwrap_or_default();
    ui.subtitle.set_text(&plural(years.len() as u32, "year", "years"));
    let grid = flow();
    grid.set_min_children_per_line(1);
    grid.set_column_spacing(10);
    grid.set_row_spacing(10);
    for (year, photos, cover) in years {
        let cover = ui.store.photo(cover).ok().flatten();
        grid.append(&card(ui, cover.as_ref(), 340, 230, &year.to_string(), &plural(photos, "photo", "photos"), move |ui| {
            ui.state.borrow_mut().year = year;
            set_view(ui, View::Months);
        }));
    }
    ui.content.append(&grid);
}

fn months(ui: &Rc<Ui>) {
    let year = ui.state.borrow().year;
    let months = ui.store.months(year).unwrap_or_default();
    ui.subtitle.set_text(&plural(months.len() as u32, "month", "months"));
    let total: u32 = months.iter().map(|m| m.1).sum();
    ui.content.append(&heading(&year.to_string(), &plural(total, "photo", "photos")));
    let grid = flow();
    grid.set_min_children_per_line(1);
    grid.set_column_spacing(10);
    grid.set_row_spacing(10);
    // January first, as on a calendar.
    for (month, photos, cover) in months.into_iter().rev() {
        let cover = ui.store.photo(cover).ok().flatten();
        grid.append(&card(ui, cover.as_ref(), 220, 180, LONG_MONTHS[(month as usize - 1).min(11)], &count(photos), move |ui| {
            go(ui, Scope::Month(year, month))
        }));
    }
    ui.content.append(&grid);
}

fn events(ui: &Rc<Ui>) {
    // A new event starts after six hours with no photos.
    let events = ui.store.events(&Filter::default(), 6).unwrap_or_default();
    ui.subtitle.set_text(&plural(events.len() as u32, "event", "events"));
    for event in events.into_iter().take(120) {
        let when = if event.first == event.last { day_name(event.first) } else { format!("{} to {}", day_name(event.first), day_name(event.last)) };
        let covers: Vec<Photo> = event.covers.iter().filter_map(|id| ui.store.photo(*id).ok().flatten()).collect();
        let place = covers.iter().map(|p| p.place.as_str()).find(|p| !p.is_empty()).unwrap_or("");
        let row = heading(&when, place);
        let open = gtk::Button::with_label(&plural(event.count, "photo", "photos"));
        open.add_css_class("kamome-pill");
        open.set_halign(gtk::Align::End);
        open.set_hexpand(true);
        let (from, to, theirs) = (event.first, event.last, ui.clone());
        open.connect_clicked(move |_| go(&theirs, Scope::Days(from, to)));
        row.append(&open);
        ui.content.append(&row);
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        for (n, photo) in covers.iter().enumerate() {
            let (width, height) = if n == 0 { (TILE * 2 + 4, TILE) } else { (TILE, TILE) };
            let overlay = picture_box(ui, photo, width, height, if n == 0 { 1024 } else { THUMB });
            let button = gtk::Button::builder().child(&overlay).build();
            button.add_css_class("kamome-tile");
            button.set_overflow(gtk::Overflow::Hidden);
            let theirs = ui.clone();
            button.connect_clicked(move |_| go(&theirs, Scope::Days(from, to)));
            strip.append(&button);
        }
        let scroll = gtk::ScrolledWindow::builder().child(&strip).vscrollbar_policy(gtk::PolicyType::Never).build();
        ui.content.append(&scroll);
    }
}

// ----- first run -----

fn welcome(ui: &Rc<Ui>) {
    let buttons = gtk::Box::new(gtk::Orientation::Vertical, 10);
    buttons.set_halign(gtk::Align::Center);
    let pictures = glib::user_special_dir(glib::UserDirectory::Pictures).filter(|p| p.is_dir());
    if let Some(pictures) = pictures {
        let mine = gtk::Button::with_label("Use my Pictures folder");
        mine.add_css_class("suggested-action");
        mine.add_css_class("pill");
        let theirs = ui.clone();
        mine.connect_clicked(move |_| add_folder(&theirs, pictures.clone()));
        buttons.append(&mine);
    }
    let other = gtk::Button::with_label("Choose another folder");
    other.add_css_class("pill");
    let theirs = ui.clone();
    other.connect_clicked(move |_| choose_folder(&theirs));
    buttons.append(&other);
    let page = adw::StatusPage::builder()
        .title("Welcome to Kamome")
        .description("Your photos stay on this computer. Kamome only reads the folder you choose: nothing in it is moved, changed or deleted, and nothing is uploaded unless you set up backup.")
        .icon_name(APP_ID)
        .child(&buttons)
        .vexpand(true)
        .build();
    ui.content.append(&page);
}

pub fn choose_folder(ui: &Rc<Ui>) {
    let dialog = gtk::FileDialog::builder().title("Choose a folder of photos").modal(true).build();
    let theirs = ui.clone();
    dialog.select_folder(Some(&ui.window), gio::Cancellable::NONE, move |chosen| {
        if let Some(path) = chosen.ok().and_then(|file| file.path()) {
            add_folder(&theirs, path);
        }
    });
}

fn add_folder(ui: &Rc<Ui>, path: PathBuf) {
    match ui.store.add_folder(&path) {
        Ok(_) => rescan(ui),
        Err(e) => toast(ui, &e.to_string()),
    }
}

/// Looks through the folders for new, changed and removed photos, in the
/// background, and redraws if anything was found.
pub fn rescan(ui: &Rc<Ui>) {
    if ui.busy.is_visible() {
        return;
    }
    ui.busy.set_text("Looking for photos…");
    ui.busy.set_visible(true);
    let db = ui.db.clone();
    let (showing, done) = (ui.clone(), ui.clone());
    let said = Cell::new(0u32);
    worker::run(
        move |progress: &dyn Fn(u32)| Store::open(&db).and_then(|store| scan(&store, progress)).map_err(|e| e.to_string()),
        move |looked: u32| {
            // Every file would flicker; every few reads well.
            if looked >= said.get() + 25 {
                said.set(looked);
                showing.busy.set_text(&format!("Looking for photos… {}", count(looked)));
            }
        },
        move |result| {
            done.busy.set_visible(false);
            match result {
                Ok(report) => {
                    if report.added + report.changed + report.missing > 0 || done.state.borrow().list.is_empty() {
                        if let Some(newest) = done.store.years().ok().and_then(|y| y.first().map(|y| y.0)) {
                            let mut state = done.state.borrow_mut();
                            if state.scope == Scope::Library && report.added > 0 {
                                state.year = newest;
                            }
                        }
                        if done.pages.visible_child_name().as_deref() == Some("photo") {
                            done.state.borrow_mut().dirty = true;
                        } else {
                            refresh(&done);
                        }
                    }
                    if report.added > 0 {
                        toast(&done, &format!("{} added", plural(report.added, "photo", "photos")));
                    }
                    if report.unreadable > 0 {
                        toast(&done, &format!("{} could not be read", plural(report.unreadable, "file", "files")));
                    }
                }
                Err(e) => toast(&done, &e),
            }
        },
    );
}

// ----- the sidebar -----

fn nav_button(ui: &Rc<Ui>, icon: &str, label: &str, number: Option<u32>, selected: bool, scope: Scope) -> gtk::Button {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.append(&gtk::Image::from_icon_name(icon));
    let name = gtk::Label::new(Some(label));
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_hexpand(true);
    name.set_xalign(0.0);
    row.append(&name);
    if let Some(number) = number {
        let n = gtk::Label::new(Some(&count(number)));
        n.add_css_class("kamome-small");
        row.append(&n);
    }
    let button = gtk::Button::builder().child(&row).build();
    button.add_css_class("flat");
    button.add_css_class("kamome-nav");
    if selected {
        button.add_css_class("selected");
    }
    let ui = ui.clone();
    button.connect_clicked(move |_| {
        if ui.split.is_collapsed() {
            ui.split.set_show_sidebar(false);
        }
        viewer::close(&ui);
        go(&ui, scope.clone());
    });
    button
}

pub fn sidebar(ui: &Rc<Ui>) {
    let (scope, year) = {
        let state = ui.state.borrow();
        (state.scope.clone(), state.year)
    };
    // The year island.
    let months = ui.store.months(year).unwrap_or_default();
    let total: u32 = months.iter().map(|m| m.1).sum();
    ui.year_label.set_text(&year.to_string());
    ui.year_count.set_text(&plural(total, "photo", "photos"));
    for (n, button) in ui.month_buttons.iter().enumerate() {
        let month = n as u32 + 1;
        let has = months.iter().any(|m| m.0 == month);
        button.set_sensitive(has);
        for class in ["has", "selected"] {
            button.remove_css_class(class);
        }
        if has {
            button.add_css_class("has");
        }
        if scope == Scope::Month(year, month) {
            button.add_css_class("selected");
        }
    }
    // The library's parts.
    clear(&ui.nav);
    let all = ui.store.count().unwrap_or(0);
    let favourites = ui.store.photos(&Filter { favorites: true, ..Filter::default() }).map(|p| p.len() as u32).unwrap_or(0);
    let in_library = matches!(scope, Scope::Library | Scope::Month(..) | Scope::Days(..) | Scope::Search(_));
    ui.nav.append(&nav_button(ui, "view-grid-symbolic", "Library", Some(all), in_library, Scope::Library));
    ui.nav.append(&nav_button(ui, "starred-symbolic", "Memories", None, scope == Scope::Memories, Scope::Memories));
    ui.nav.append(&nav_button(ui, "emote-love-symbolic", "Favourites", Some(favourites), scope == Scope::Favourites, Scope::Favourites));
    // Albums.
    clear(&ui.albums);
    for album in ui.store.albums().unwrap_or_default() {
        let selected = matches!(&scope, Scope::Album(id, _) if *id == album.id);
        ui.albums.append(&nav_button(ui, "folder-symbolic", &album.name, Some(album.count), selected, Scope::Album(album.id, album.name.clone())));
    }
    dialogs::backup_line(ui);
}

fn step_year(ui: &Rc<Ui>, by: i32) {
    let mut years: Vec<i32> = ui.store.years().unwrap_or_default().into_iter().map(|y| y.0).collect();
    years.sort_unstable();
    let now = ui.state.borrow().year;
    let next = if by < 0 { years.iter().rev().find(|y| **y < now) } else { years.iter().find(|y| **y > now) };
    if let Some(next) = next {
        ui.state.borrow_mut().year = *next;
        let showing_months = {
            let state = ui.state.borrow();
            state.scope == Scope::Library && state.view == View::Months
        };
        if showing_months {
            later(ui);
        } else {
            sidebar(ui);
        }
    }
}

// ----- the window -----

fn build(app: &adw::Application) {
    let db = std::env::var_os("KAMOME_DB").map(PathBuf::from).unwrap_or_else(|| glib::user_data_dir().join("kamome/kamome.db"));
    let cache = std::env::var_os("KAMOME_CACHE").map(PathBuf::from).unwrap_or_else(|| glib::user_cache_dir().join("kamome"));
    let window = adw::ApplicationWindow::builder().application(app).title("Kamome").default_width(1180).default_height(760).width_request(360).height_request(420).build();
    window.add_css_class("kamome");
    let store = match Store::open(&db) {
        Ok(store) => store,
        Err(e) => {
            let page = adw::StatusPage::builder().title("Kamome could not open its library").description(e.to_string()).icon_name("dialog-error-symbolic").build();
            let view = adw::ToolbarView::new();
            view.add_top_bar(&adw::HeaderBar::new());
            view.set_content(Some(&page));
            window.set_content(Some(&view));
            window.present();
            return;
        }
    };

    // The sidebar.
    let side = gtk::Box::new(gtk::Orientation::Vertical, 6);
    side.add_css_class("kamome-sidebar");
    let side_head = adw::HeaderBar::new();
    side_head.set_show_end_title_buttons(false);
    side_head.set_show_start_title_buttons(false);
    let brand = gtk::Label::new(Some("Kamome"));
    brand.add_css_class("kamome-brand");
    side_head.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    side_head.pack_start(&brand);
    let menu = gio::Menu::new();
    menu.append(Some("Look for New Photos"), Some("win.scan"));
    menu.append(Some("Add a Folder…"), Some("win.add-folder"));
    menu.append(Some("New Album…"), Some("win.new-album"));
    menu.append(Some("Backup…"), Some("win.backup"));
    menu.append(Some("About Kamome"), Some("win.about"));
    let menu_button = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).tooltip_text("Menu").build();
    side_head.pack_end(&menu_button);
    side.append(&side_head);

    let import = gtk::Button::new();
    let import_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    import_row.append(&gtk::Image::from_icon_name("document-save-symbolic"));
    import_row.append(&gtk::Label::new(Some("Import")));
    import.set_child(Some(&import_row));
    import.add_css_class("kamome-import");
    import.set_halign(gtk::Align::Start);
    import.set_margin_start(12);
    import.set_action_name(Some("win.import"));
    side.append(&import);

    let island = gtk::Box::new(gtk::Orientation::Vertical, 6);
    island.add_css_class("kamome-island");
    let island_head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let year_label = gtk::Label::new(None);
    year_label.add_css_class("kamome-year");
    let year_count = gtk::Label::new(None);
    year_count.add_css_class("kamome-small");
    year_count.set_hexpand(true);
    year_count.set_xalign(0.0);
    let earlier = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Earlier year").build();
    let later_year = gtk::Button::builder().icon_name("go-next-symbolic").tooltip_text("Later year").build();
    for button in [&earlier, &later_year] {
        button.add_css_class("flat");
        button.add_css_class("circular");
    }
    island_head.append(&year_label);
    island_head.append(&year_count);
    island_head.append(&earlier);
    island_head.append(&later_year);
    island.append(&island_head);
    let month_grid = gtk::Grid::builder().column_spacing(4).row_spacing(4).column_homogeneous(true).build();
    let mut month_buttons = Vec::new();
    for (n, name) in MONTHS.iter().enumerate() {
        let button = gtk::Button::with_label(name);
        button.add_css_class("kamome-month");
        month_grid.attach(&button, (n % 4) as i32, (n / 4) as i32, 1, 1);
        month_buttons.push(button);
    }
    island.append(&month_grid);
    side.append(&island);

    let nav = gtk::Box::new(gtk::Orientation::Vertical, 2);
    side.append(&nav);
    let albums_title = gtk::Label::new(Some("Albums"));
    albums_title.add_css_class("kamome-section");
    albums_title.set_xalign(0.0);
    side.append(&albums_title);
    let albums = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let albums_scroll = gtk::ScrolledWindow::builder().child(&albums).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    side.append(&albums_scroll);
    let busy = gtk::Label::new(None);
    busy.add_css_class("kamome-small");
    busy.set_visible(false);
    busy.set_xalign(0.0);
    busy.set_margin_start(16);
    side.append(&busy);
    let backup = gtk::Button::new();
    backup.add_css_class("kamome-island");
    backup.add_css_class("kamome-backup");
    let backup_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let backup_head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    backup_head.append(&gtk::Image::from_icon_name("folder-remote-symbolic"));
    let backup_name = gtk::Label::new(Some("Backup"));
    backup_name.add_css_class("kamome-chip-title");
    backup_head.append(&backup_name);
    backup_box.append(&backup_head);
    let backup_line = gtk::Label::new(Some("Not set up"));
    backup_line.add_css_class("kamome-small");
    backup_line.set_xalign(0.0);
    backup_line.set_ellipsize(gtk::pango::EllipsizeMode::End);
    backup_box.append(&backup_line);
    backup.set_child(Some(&backup_box));
    backup.set_action_name(Some("win.backup"));
    side.append(&backup);

    // The photos.
    let header = adw::HeaderBar::new();
    let titles = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let show_side = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Show the sidebar").visible(false).active(true).build();
    let title = gtk::Label::new(Some("Library"));
    title.add_css_class("kamome-title");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let subtitle = gtk::Label::new(None);
    subtitle.add_css_class("kamome-subtitle");
    subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
    titles.append(&title);
    titles.append(&subtitle);
    header.pack_start(&show_side);
    header.pack_start(&titles);
    header.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    // The same four choices twice: in the header, and along the bottom
    // when the window is narrow.
    let mut view_buttons = Vec::new();
    let mut switchers = Vec::new();
    for _ in 0..2 {
        let switcher = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        switcher.add_css_class("kamome-switcher");
        for (view, name) in [(View::Years, "Years"), (View::Months, "Months"), (View::Events, "Events"), (View::All, "All")] {
            let button = gtk::ToggleButton::with_label(name);
            switcher.append(&button);
            view_buttons.push((view, button));
        }
        switchers.push(switcher);
    }
    let (switcher, low_switcher) = (switchers.remove(0), switchers.remove(0));
    low_switcher.set_halign(gtk::Align::Center);
    low_switcher.set_margin_bottom(10);
    low_switcher.set_visible(false);
    let search_button = gtk::ToggleButton::builder().icon_name("system-search-symbolic").tooltip_text("Search").build();
    search_button.add_css_class("circular");
    header.pack_end(&search_button);
    header.pack_end(&switcher);
    let search = gtk::SearchEntry::builder().placeholder_text("File names, cameras, places, albums").hexpand(true).build();
    let search_bar = gtk::SearchBar::builder().child(&search).build();
    search_bar.connect_entry(&search);
    search_button.bind_property("active", &search_bar, "search-mode-enabled").bidirectional().sync_create().build();

    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.add_css_class("kamome-content");
    let scroller = gtk::ScrolledWindow::builder().child(&content).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    scroller.add_css_class("kamome-sheet");
    let grid_page = adw::ToolbarView::new();
    grid_page.add_top_bar(&header);
    grid_page.add_top_bar(&search_bar);
    grid_page.set_content(Some(&scroller));
    grid_page.add_bottom_bar(&low_switcher);

    let viewer = viewer::Viewer::new();
    let pages = gtk::Stack::new();
    pages.set_transition_type(gtk::StackTransitionType::Crossfade);
    pages.add_named(&grid_page, Some("grid"));
    pages.add_named(&viewer.page, Some("photo"));

    let split = adw::OverlaySplitView::new();
    split.set_min_sidebar_width(232.0);
    split.set_max_sidebar_width(232.0);
    split.set_sidebar(Some(&side));
    split.set_content(Some(&pages));
    show_side.bind_property("active", &split, "show-sidebar").bidirectional().sync_create().build();
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, 720.0, adw::LengthUnit::Sp));
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    narrow.add_setter(&show_side, "visible", Some(&true.to_value()));
    window.add_breakpoint(narrow);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&split));
    window.set_content(Some(&toasts));

    let newest = store.years().ok().and_then(|y| y.first().map(|y| y.0)).unwrap_or_else(|| today().year());
    let ui = Rc::new(Ui {
        db,
        store,
        window: window.clone(),
        toasts,
        thumbs: worker::Thumbs::new(cache),
        state: RefCell::new(State {
            scope: Scope::Library,
            view: View::All,
            year: newest,
            list: Vec::new(),
            index: 0,
            loaded: 0,
            more: false,
            last_day: None,
            dirty: false,
        }),
        pages,
        split,
        title,
        subtitle,
        switcher,
        low_switcher,
        side,
        view_buttons,
        search,
        scroller,
        content,
        year_label,
        year_count,
        month_buttons,
        nav,
        albums,
        backup_line,
        busy,
        viewer,
        setting_up: Cell::new(false),
    });

    for (view, button) in &ui.view_buttons {
        let (theirs, view) = (ui.clone(), *view);
        button.connect_toggled(move |button| {
            if theirs.setting_up.get() {
                return;
            }
            if button.is_active() {
                set_view(&theirs, view);
            } else if theirs.state.borrow().view == view {
                // Pressing the chosen view again leaves it chosen.
                theirs.setting_up.set(true);
                button.set_active(true);
                theirs.setting_up.set(false);
            }
        });
    }
    for (n, button) in ui.month_buttons.iter().enumerate() {
        let theirs = ui.clone();
        button.connect_clicked(move |_| {
            let year = theirs.state.borrow().year;
            if theirs.split.is_collapsed() {
                theirs.split.set_show_sidebar(false);
            }
            viewer::close(&theirs);
            go(&theirs, Scope::Month(year, n as u32 + 1));
        });
    }
    // Narrow: the sidebar slides over the photos, so it needs a solid
    // background, and the view choices move to the bottom.
    let theirs = ui.clone();
    ui.split.connect_collapsed_notify(move |split| {
        if split.is_collapsed() {
            theirs.side.add_css_class("solid");
        } else {
            theirs.side.remove_css_class("solid");
        }
        let state = theirs.state.borrow();
        let switching = state.scope == Scope::Library && !theirs.store.folders().unwrap_or_default().is_empty();
        theirs.switcher.set_visible(switching && !split.is_collapsed());
        theirs.low_switcher.set_visible(switching && split.is_collapsed());
    });
    let theirs = ui.clone();
    earlier.connect_clicked(move |_| step_year(&theirs, -1));
    let theirs = ui.clone();
    later_year.connect_clicked(move |_| step_year(&theirs, 1));
    let theirs = ui.clone();
    ui.search.connect_search_changed(move |entry| {
        let text = entry.text().trim().to_string();
        if text.is_empty() {
            if matches!(theirs.state.borrow().scope, Scope::Search(_)) {
                go(&theirs, Scope::Library);
            }
        } else {
            go(&theirs, Scope::Search(text));
        }
    });
    let theirs = ui.clone();
    ui.scroller.vadjustment().connect_value_changed(move |adj| {
        let near_end = adj.value() + adj.page_size() > adj.upper() - 900.0;
        if near_end && theirs.state.borrow().more {
            // Not again until this lot is in.
            theirs.state.borrow_mut().more = false;
            let theirs = theirs.clone();
            glib::idle_add_local_once(move || more(&theirs));
        }
    });

    let action = |name: &str, run: fn(&Rc<Ui>)| {
        let action = gio::SimpleAction::new(name, None);
        let theirs = ui.clone();
        action.connect_activate(move |_, _| run(&theirs));
        window.add_action(&action);
    };
    action("scan", rescan);
    action("add-folder", choose_folder);
    action("import", dialogs::import);
    action("backup", dialogs::backup);
    action("new-album", |ui| dialogs::new_album(ui, None));
    action("about", |ui| {
        adw::AboutDialog::builder()
            .application_name("Kamome")
            .application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .comments("Photos for GNOME. Your photos stay on this computer.")
            .license_type(gtk::License::Gpl30)
            .website("https://github.com/Valkyrii070/Kamome")
            .build()
            .present(Some(&ui.window));
    });

    viewer::connect(&ui);
    refresh(&ui);
    window.present();
    if !ui.store.folders().unwrap_or_default().is_empty() {
        rescan(&ui);
    }
}

fn load_style() -> String {
    format!("@define-color accent_bg_color #007184;\n@define-color accent_color {};\n{}", if adw::StyleManager::default().is_dark() { "#5cc4d2" } else { "#007184" }, include_str!("style.css"))
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| {
        let provider = gtk::CssProvider::new();
        let style = adw::StyleManager::default();
        provider.load_from_string(&load_style());
        let again = provider.clone();
        style.connect_dark_notify(move |_| again.load_from_string(&load_style()));
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            // The app's own icon, when run without being installed.
            let icons = gtk::IconTheme::for_display(&display);
            if let Some(dir) = std::env::var_os("KAMOME_ICONS") {
                icons.add_search_path(dir);
            }
        }
    });
    app.connect_activate(|app| match app.active_window() {
        Some(window) => window.present(),
        None => build(app),
    });
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_plurals_read_well() {
        assert_eq!(count(7), "7");
        assert_eq!(count(2480), "2,480");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(plural(1, "photo", "photos"), "1 photo");
        assert_eq!(plural(2080, "photo", "photos"), "2,080 photos");
    }

    #[test]
    fn a_month_covers_its_first_to_last_day() {
        let f = filter_for(&Scope::Month(2026, 12));
        assert_eq!((f.from, f.to), (NaiveDate::from_ymd_opt(2026, 12, 1), NaiveDate::from_ymd_opt(2026, 12, 31)));
        let f = filter_for(&Scope::Month(2024, 2));
        assert_eq!(f.to, NaiveDate::from_ymd_opt(2024, 2, 29));
    }
}
