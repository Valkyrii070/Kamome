//! One photo, large, with what is known about it beside it.

use crate::{count, day_name, dialogs, later, toast, Ui};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use kamome_engine::{Kind, Photo};
use std::cell::Cell;
use std::rc::Rc;

/// The size the open photo is shown at. It is made by the engine, so it
/// is the right way up and HEIC and videos work like any other photo.
const LARGE: u32 = 2048;

pub struct Viewer {
    pub page: adw::ToolbarView,
    back: gtk::Button,
    title: gtk::Label,
    subtitle: gtk::Label,
    picture: gtk::Picture,
    problem: gtk::Label,
    previous: gtk::Button,
    next: gtk::Button,
    favourite: gtk::ToggleButton,
    album: gtk::MenuButton,
    album_list: gtk::Box,
    play: gtk::Button,
    info: gtk::Box,
    /// Counts the photos shown, so a picture that arrives late for a
    /// photo already left is dropped.
    turn: Cell<u32>,
    /// The size of the picture on show, so a small one that arrives
    /// after the large one does not replace it.
    showing: Cell<u32>,
    setting_up: Cell<bool>,
}

impl Viewer {
    pub fn new() -> Viewer {
        let header = adw::HeaderBar::new();
        let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Back to the photos").build();
        header.pack_start(&back);
        let titles = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let title = gtk::Label::new(None);
        title.add_css_class("kamome-title");
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let subtitle = gtk::Label::new(None);
        subtitle.add_css_class("kamome-subtitle");
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
        titles.append(&title);
        titles.append(&subtitle);
        header.pack_start(&titles);
        header.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
        let favourite = gtk::ToggleButton::builder().icon_name("emote-love-symbolic").tooltip_text("Favourite").build();
        favourite.add_css_class("kamome-heart");
        let album_list = gtk::Box::new(gtk::Orientation::Vertical, 4);
        album_list.add_css_class("kamome-popover");
        let popover = gtk::Popover::builder().child(&album_list).build();
        let album = gtk::MenuButton::builder().icon_name("folder-new-symbolic").tooltip_text("Albums").popover(&popover).build();
        let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text("Play in your video player").build();
        let info_button = gtk::ToggleButton::builder().icon_name("help-about-symbolic").tooltip_text("Details").active(true).build();
        for button in [favourite.upcast_ref::<gtk::Widget>(), album.upcast_ref(), play.upcast_ref(), info_button.upcast_ref()] {
            button.add_css_class("circular");
        }
        header.pack_end(&info_button);
        header.pack_end(&album);
        header.pack_end(&favourite);
        header.pack_end(&play);

        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        let stage = gtk::Overlay::new();
        stage.add_css_class("kamome-stage");
        stage.set_child(Some(&picture));
        let problem = gtk::Label::new(None);
        problem.set_wrap(true);
        problem.set_halign(gtk::Align::Center);
        problem.set_valign(gtk::Align::Center);
        problem.set_visible(false);
        stage.add_overlay(&problem);
        let previous = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Previous photo").build();
        let next = gtk::Button::builder().icon_name("go-next-symbolic").tooltip_text("Next photo").build();
        for (button, side) in [(&previous, gtk::Align::Start), (&next, gtk::Align::End)] {
            button.add_css_class("circular");
            button.add_css_class("osd");
            button.add_css_class("kamome-step");
            button.set_halign(side);
            button.set_valign(gtk::Align::Center);
            stage.add_overlay(button);
        }

        let info = gtk::Box::new(gtk::Orientation::Vertical, 12);
        info.add_css_class("kamome-info");
        info.set_size_request(250, -1);
        info_button.bind_property("active", &info, "visible").sync_create().build();
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        body.add_css_class("kamome-viewer");
        body.append(&stage);
        body.append(&info);
        let page = adw::ToolbarView::new();
        page.add_top_bar(&header);
        page.set_content(Some(&body));
        Viewer {
            page,
            back,
            title,
            subtitle,
            picture,
            problem,
            previous,
            next,
            favourite,
            album,
            album_list,
            play,
            info,
            turn: Cell::new(0),
            showing: Cell::new(0),
            setting_up: Cell::new(false),
        }
    }
}

fn current(ui: &Ui) -> Option<Photo> {
    let state = ui.state.borrow();
    state.list.get(state.index).cloned()
}

pub fn open(ui: &Rc<Ui>, index: usize) {
    ui.state.borrow_mut().index = index;
    ui.pages.set_visible_child_name("photo");
    show(ui);
}

/// Back to the grid. It is redrawn if a favourite or an album changed.
pub fn close(ui: &Rc<Ui>) {
    if ui.pages.visible_child_name().as_deref() != Some("photo") {
        return;
    }
    ui.viewer.turn.set(ui.viewer.turn.get() + 1);
    ui.viewer.picture.set_paintable(gdk::Paintable::NONE);
    ui.pages.set_visible_child_name("grid");
    if ui.state.borrow().dirty {
        later(ui);
    }
}

fn step(ui: &Rc<Ui>, by: i64) {
    let (index, len) = {
        let state = ui.state.borrow();
        (state.index as i64, state.list.len() as i64)
    };
    let to = index + by;
    if to >= 0 && to < len {
        ui.state.borrow_mut().index = to as usize;
        show(ui);
    }
}

fn line(icon: &str, main: &str, detail: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let image = gtk::Image::from_icon_name(icon);
    image.set_valign(gtk::Align::Start);
    row.append(&image);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let first = gtk::Label::new(Some(main));
    first.set_xalign(0.0);
    first.set_wrap(true);
    first.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    text.append(&first);
    if !detail.is_empty() {
        let second = gtk::Label::new(Some(detail));
        second.set_xalign(0.0);
        second.set_wrap(true);
        second.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        second.add_css_class("kamome-small");
        text.append(&second);
    }
    row.append(&text);
    row
}

fn megabytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{} KB", (bytes / 1000).max(1))
    }
}

fn show(ui: &Rc<Ui>) {
    let Some(photo) = current(ui) else {
        close(ui);
        return;
    };
    let viewer = &ui.viewer;
    let turn = viewer.turn.get() + 1;
    viewer.turn.set(turn);
    let (index, len) = {
        let state = ui.state.borrow();
        (state.index, state.list.len())
    };
    let taken = chrono::DateTime::from_timestamp(photo.taken, 0).map(|t| t.naive_utc());
    viewer.title.set_text(&day_name(photo.day()));
    let time = taken.map(|t| t.format("%-I:%M %p").to_string()).unwrap_or_default();
    viewer.subtitle.set_text(&format!("{time} · {} of {}", count(index as u32 + 1), count(len as u32)));
    viewer.previous.set_visible(index > 0);
    viewer.next.set_visible(index + 1 < len);
    viewer.play.set_visible(photo.kind == Kind::Video);
    viewer.setting_up.set(true);
    viewer.favourite.set_active(photo.favorite);
    viewer.setting_up.set(false);

    // The small picture first, which is usually ready, then the large one.
    viewer.problem.set_visible(false);
    viewer.picture.set_paintable(gdk::Paintable::NONE);
    viewer.showing.set(0);
    for size in [crate::THUMB, LARGE] {
        let theirs = ui.clone();
        ui.thumbs.request(&photo, size, move |file| {
            let viewer = &theirs.viewer;
            if viewer.turn.get() != turn {
                return;
            }
            match file {
                Some(file) if size > viewer.showing.get() => {
                    viewer.showing.set(size);
                    viewer.picture.set_filename(Some(file));
                }
                Some(_) => {}
                None if size == LARGE && viewer.picture.paintable().is_none() => {
                    viewer.problem.set_text("This one cannot be shown here.\nThe file itself is untouched.");
                    viewer.problem.set_visible(true);
                }
                None => {}
            }
        });
    }

    // What is known about it.
    let info = &viewer.info;
    while let Some(child) = info.first_child() {
        info.remove(&child);
    }
    let heading = gtk::Label::new(Some("Details"));
    heading.add_css_class("kamome-heading-title");
    heading.set_xalign(0.0);
    info.append(&heading);
    let date = taken.map(|t| t.format("%A, %B %-d, %Y").to_string()).unwrap_or_default();
    let sure = if photo.taken_from == "file" { " · from the file's date" } else { "" };
    info.append(&line("x-office-calendar-symbolic", &date, &format!("{time}{sure}")));
    let size = if photo.width > 0 {
        format!("{} × {} · {}", photo.width, photo.height, megabytes(photo.size))
    } else {
        megabytes(photo.size)
    };
    info.append(&line("image-x-generic-symbolic", &photo.name, &size));
    if !photo.camera.is_empty() {
        info.append(&line("camera-photo-symbolic", &photo.camera, ""));
    }
    if !photo.place.is_empty() {
        info.append(&line("mark-location-symbolic", &photo.place, "The nearest town, worked out on this computer"));
    }
    let albums = ui.store.albums().unwrap_or_default();
    let inside = ui.store.albums_of(photo.id).unwrap_or_default();
    let names: Vec<&str> = albums.iter().filter(|a| inside.contains(&a.id)).map(|a| a.name.as_str()).collect();
    if !names.is_empty() {
        info.append(&line("folder-symbolic", &names.join(", "), if names.len() == 1 { "Album" } else { "Albums" }));
    }
    let folder = std::path::Path::new(&photo.path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    info.append(&line("folder-open-symbolic", &folder, "Where the file is"));

    // The album list: a tick for each album the photo is in.
    let list = &viewer.album_list;
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    for album in &albums {
        let check = gtk::CheckButton::builder().label(&album.name).active(inside.contains(&album.id)).build();
        let (theirs, album_id, photo_id) = (ui.clone(), album.id, photo.id);
        check.connect_toggled(move |check| {
            let done = if check.is_active() { theirs.store.add_to_album(album_id, &[photo_id]) } else { theirs.store.remove_from_album(album_id, &[photo_id]) };
            match done {
                Ok(()) => theirs.state.borrow_mut().dirty = true,
                Err(e) => toast(&theirs, &e.to_string()),
            }
        });
        list.append(&check);
    }
    let new = gtk::Button::with_label("New album…");
    new.add_css_class("flat");
    let (theirs, photo_id) = (ui.clone(), photo.id);
    new.connect_clicked(move |_| {
        theirs.viewer.album.popdown();
        dialogs::new_album(&theirs, Some(photo_id));
    });
    list.append(&new);
}

/// Redraws the open photo's details, after an album was made for it.
pub fn again(ui: &Rc<Ui>) {
    if ui.pages.visible_child_name().as_deref() == Some("photo") {
        show(ui);
    }
}

pub fn connect(ui: &Rc<Ui>) {
    let viewer = &ui.viewer;
    let theirs = ui.clone();
    viewer.back.connect_clicked(move |_| close(&theirs));
    let theirs = ui.clone();
    viewer.previous.connect_clicked(move |_| step(&theirs, -1));
    let theirs = ui.clone();
    viewer.next.connect_clicked(move |_| step(&theirs, 1));
    let theirs = ui.clone();
    viewer.favourite.connect_toggled(move |button| {
        if theirs.viewer.setting_up.get() {
            return;
        }
        let Some(photo) = current(&theirs) else { return };
        match theirs.store.set_favorite(photo.id, button.is_active()) {
            Ok(()) => {
                let mut state = theirs.state.borrow_mut();
                let index = state.index;
                if let Some(photo) = state.list.get_mut(index) {
                    photo.favorite = button.is_active();
                }
                state.dirty = true;
            }
            Err(e) => toast(&theirs, &e.to_string()),
        }
    });
    let theirs = ui.clone();
    viewer.play.connect_clicked(move |_| {
        if let Some(photo) = current(&theirs) {
            gtk::FileLauncher::new(Some(&gio::File::for_path(&photo.path))).launch(Some(&theirs.window), gio::Cancellable::NONE, |_| {});
        }
    });
    // Arrow keys step through; Escape goes back.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let theirs = ui.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if theirs.pages.visible_child_name().as_deref() != Some("photo") {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::Left => step(&theirs, -1),
            gdk::Key::Right => step(&theirs, 1),
            gdk::Key::Escape => close(&theirs),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    ui.window.add_controller(keys);
}
