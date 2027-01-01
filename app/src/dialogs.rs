//! The windows that ask for something: a new album, an import, backup.

use crate::{count, later, plural, secrets, toast, viewer, worker, Scope, Ui};
use adw::prelude::*;
use gtk::gio;
use kamome_engine::backup::{backup as run_backup, test as test_server};
use kamome_engine::import::{import as run_import, sources, usual_places};
use kamome_engine::{Store, Target};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn sheet(title: &str, width: i32) -> (adw::Dialog, gtk::Box) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.add_css_class("kamome-dialog");
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    // A fixed height and a scrolling body: the window does not jump, or
    // complain, as lines come and go.
    let scroll = gtk::ScrolledWindow::builder().child(&body).hscrollbar_policy(gtk::PolicyType::Never).build();
    view.set_content(Some(&scroll));
    let dialog = adw::Dialog::builder().title(title).content_width(width).content_height(470).child(&view).build();
    (dialog, body)
}

fn note(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class("kamome-note");
    label
}

// ----- albums -----

/// Asks for a name and makes the album; `with` is a photo to put in it.
pub fn new_album(ui: &Rc<Ui>, with: Option<i64>) {
    let dialog = adw::AlertDialog::new(Some("New album"), None);
    let name = gtk::Entry::builder().placeholder_text("Name").activates_default(true).build();
    dialog.set_extra_child(Some(&name));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("make", "Create");
    dialog.set_response_appearance("make", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("make"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&name));
    let theirs = ui.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "make" {
            return;
        }
        match theirs.store.create_album(&name.text()) {
            Ok(album) => {
                if let Some(photo) = with {
                    if let Err(e) = theirs.store.add_to_album(album.id, &[photo]) {
                        toast(&theirs, &e.to_string());
                    }
                    theirs.state.borrow_mut().dirty = true;
                    crate::sidebar(&theirs);
                    viewer::again(&theirs);
                } else {
                    crate::go(&theirs, Scope::Album(album.id, album.name));
                }
            }
            Err(e) => toast(&theirs, &e.to_string()),
        }
    });
    dialog.present(Some(&ui.window));
}

// ----- import -----

fn places_to_look() -> Vec<PathBuf> {
    match std::env::var_os("KAMOME_TEST_SOURCES") {
        Some(dir) => vec![PathBuf::from(dir)],
        None => usual_places(),
    }
}

pub fn import(ui: &Rc<Ui>) {
    let Some(into) = ui.store.folders().ok().and_then(|f| f.into_iter().next()) else {
        toast(ui, "Choose your photo folder first");
        return;
    };
    let (dialog, body) = sheet("Import", 520);
    let title = gtk::Label::new(Some("Bring in photos from a phone, a camera or a folder"));
    title.add_css_class("kamome-heading-title");
    title.set_wrap(true);
    title.set_xalign(0.0);
    body.append(&title);
    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.set_wrap(true);
    let bar = gtk::ProgressBar::new();
    bar.set_visible(false);
    let list = adw::PreferencesGroup::new();

    // Starts the copy and shows how it goes.
    let start: Rc<dyn Fn(PathBuf)> = {
        let (ui, status, bar, list, into) = (ui.clone(), status.clone(), bar.clone(), list.clone(), PathBuf::from(&into.path));
        Rc::new(move |from: PathBuf| {
            list.set_sensitive(false);
            bar.set_visible(true);
            bar.set_fraction(0.0);
            status.set_text("Looking at what is there…");
            let (db, into) = (ui.db.clone(), into.clone());
            let (bar, status2, status3, list, ui) = (bar.clone(), status.clone(), status.clone(), list.clone(), ui.clone());
            worker::run(
                move |progress: &dyn Fn((u32, u32))| {
                    Store::open(&db).and_then(|store| run_import(&store, &from, &into, |n, of| progress((n, of)))).map_err(|e| e.to_string())
                },
                move |(n, of): (u32, u32)| {
                    bar.set_fraction(if of == 0 { 0.0 } else { n as f64 / of as f64 });
                    status2.set_text(&format!("{} of {}", count(n), count(of)));
                },
                move |result| {
                    list.set_sensitive(true);
                    match result {
                        Ok(report) => {
                            let mut text = format!("{} copied.", plural(report.copied, "photo", "photos"));
                            if report.already > 0 {
                                text.push_str(&format!(" {} already in your library, left alone.", count(report.already)));
                            }
                            if report.failed > 0 {
                                text.push_str(&format!(" {} could not be copied.", count(report.failed)));
                            }
                            status3.set_text(&text);
                            if report.copied > 0 {
                                if let Some(newest) = ui.store.years().ok().and_then(|y| y.first().map(|y| y.0)) {
                                    ui.state.borrow_mut().year = newest;
                                }
                                later(&ui);
                            }
                        }
                        Err(e) => status3.set_text(&e),
                    }
                },
            );
        })
    };

    let found = sources(&places_to_look());
    for source in &found {
        let row = adw::ActionRow::builder().title(&source.name).subtitle("Plugged in").build();
        row.add_prefix(&gtk::Image::from_icon_name("phone-symbolic"));
        let button = gtk::Button::with_label("Import");
        button.add_css_class("suggested-action");
        button.set_valign(gtk::Align::Center);
        let (start, path) = (start.clone(), source.path.clone());
        button.connect_clicked(move |_| start(path.clone()));
        row.add_suffix(&button);
        list.add(&row);
    }
    if found.is_empty() {
        let row = adw::ActionRow::builder()
            .title("No phone or camera found")
            .subtitle("Plug the iPhone in with a cable, unlock it, and tap Trust. Then open Import again.")
            .build();
        row.add_prefix(&gtk::Image::from_icon_name("phone-symbolic"));
        list.add(&row);
    }
    let row = adw::ActionRow::builder().title("A folder").subtitle("A camera card, a drive, or photos you copied over").build();
    row.add_prefix(&gtk::Image::from_icon_name("folder-symbolic"));
    let choose = gtk::Button::with_label("Choose…");
    choose.set_valign(gtk::Align::Center);
    let (theirs, start2) = (ui.clone(), start.clone());
    choose.connect_clicked(move |_| {
        let picker = gtk::FileDialog::builder().title("Import from a folder").modal(true).build();
        let start = start2.clone();
        picker.select_folder(Some(&theirs.window), gio::Cancellable::NONE, move |chosen| {
            if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                start(path);
            }
        });
    });
    row.add_suffix(&choose);
    list.add(&row);
    body.append(&list);
    body.append(&bar);
    body.append(&status);
    body.append(&note(&format!(
        "Importing copies photos into {}, in a folder for each month, and leaves them on the phone. Photos you already have are passed over.",
        into.path
    )));
    dialog.present(Some(&ui.window));
}

// ----- backup -----

/// The line under "Backup" in the sidebar.
pub fn backup_line(ui: &Rc<Ui>) {
    let text = match ui.store.backup_targets().unwrap_or_default().first() {
        None => "Not set up".to_string(),
        Some(target) => {
            let done = ui.store.backed_up_count(target.id).unwrap_or(0);
            let waiting = ui.store.not_backed_up(target.id).map(|p| p.len() as u32).unwrap_or(0);
            if waiting == 0 { format!("{} backed up", count(done)) } else { format!("{} backed up · {} waiting", count(done), count(waiting)) }
        }
    };
    ui.backup_line.set_text(&text);
}

pub fn backup(ui: &Rc<Ui>) {
    let (dialog, body) = sheet("Backup", 520);
    fill_backup(ui, &dialog, &body);
    dialog.present(Some(&ui.window));
}

fn fill_backup(ui: &Rc<Ui>, dialog: &adw::Dialog, body: &gtk::Box) {
    while let Some(child) = body.first_child() {
        body.remove(&child);
    }
    match ui.store.backup_targets().unwrap_or_default().into_iter().next() {
        None => backup_setup(ui, dialog, body),
        Some(target) => backup_status(ui, dialog, body, target),
    }
}

fn backup_setup(ui: &Rc<Ui>, dialog: &adw::Dialog, body: &gtk::Box) {
    let title = gtk::Label::new(Some("Keep a second copy on your own server"));
    title.add_css_class("kamome-heading-title");
    title.set_xalign(0.0);
    title.set_wrap(true);
    body.append(&title);
    let group = adw::PreferencesGroup::new();
    let address = adw::EntryRow::builder().title("Folder address (https://…)").build();
    let user = adw::EntryRow::builder().title("User name").build();
    let password = adw::PasswordEntryRow::builder().title("Password or app password").build();
    group.add(&address);
    group.add(&user);
    group.add(&password);
    body.append(&group);
    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.set_wrap(true);
    body.append(&status);
    let connect = gtk::Button::with_label("Connect");
    connect.add_css_class("suggested-action");
    connect.add_css_class("pill");
    connect.set_halign(gtk::Align::Center);
    body.append(&connect);
    body.append(&note(
        "For Nextcloud the address looks like https://your.server/remote.php/dav/files/you/Photos. Any WebDAV server works. \
         Your photos always stay on this computer; backup only adds copies on the server and never changes or deletes anything there. \
         The password is kept in the GNOME keyring, not in a file. Google Drive and OneDrive are not built yet.",
    ));
    let (theirs, dialog, body) = (ui.clone(), dialog.clone(), body.clone());
    connect.connect_clicked(move |button| {
        let (url, name, secret) = (address.text().trim().to_string(), user.text().trim().to_string(), password.text().to_string());
        if let Err(e) = kamome_engine::backup::check_address(&url) {
            status.set_text(&e.to_string());
            return;
        }
        if name.is_empty() || secret.is_empty() {
            status.set_text("Fill in the user name and the password.");
            return;
        }
        button.set_sensitive(false);
        status.set_text("Checking the server…");
        let trial = Target { id: 0, url: url.clone(), user: name.clone() };
        let (theirs, dialog, body, status, button) = (theirs.clone(), dialog.clone(), body.clone(), status.clone(), button.clone());
        worker::run(
            move |_: &dyn Fn(())| test_server(&trial, &secret).map(|()| secret).map_err(|e| e.to_string()),
            |_| {},
            move |result| {
                button.set_sensitive(true);
                let secret = match result {
                    Ok(secret) => secret,
                    Err(e) => {
                        status.set_text(&format!("That did not work: {e}."));
                        return;
                    }
                };
                match theirs.store.add_backup_target(&url, &name) {
                    Ok(target) => {
                        let (again, dialog, body, kept) = (theirs.clone(), dialog.clone(), body.clone(), target.clone());
                        worker::run(
                            move |_: &dyn Fn(())| secrets::save(&kept, &secret),
                            |_| {},
                            move |saved| {
                                if let Err(e) = saved {
                                    toast(&again, &format!("The password could not be kept in the keyring ({e}); you will be asked for it."));
                                }
                                backup_line(&again);
                                fill_backup(&again, &dialog, &body);
                            },
                        );
                    }
                    Err(e) => status.set_text(&e.to_string()),
                }
            },
        );
    });
}

fn backup_status(ui: &Rc<Ui>, dialog: &adw::Dialog, body: &gtk::Box, target: Target) {
    let done = ui.store.backed_up_count(target.id).unwrap_or(0);
    let waiting = ui.store.not_backed_up(target.id).map(|p| p.len() as u32).unwrap_or(0);
    let title = gtk::Label::new(Some(&if waiting == 0 && done > 0 { "Everything is backed up".to_string() } else { format!("{} waiting to be backed up", plural(waiting, "photo", "photos")) }));
    title.add_css_class("kamome-heading-title");
    title.set_xalign(0.0);
    body.append(&title);
    let group = adw::PreferencesGroup::new();
    let server = adw::ActionRow::builder().title(&target.url).subtitle(format!("Signed in as {}", target.user)).build();
    server.add_prefix(&gtk::Image::from_icon_name("folder-remote-symbolic"));
    group.add(&server);
    let safe = adw::ActionRow::builder().title(format!("{} safe on the server", plural(done, "photo", "photos"))).build();
    safe.add_prefix(&gtk::Image::from_icon_name("emblem-ok-symbolic"));
    group.add(&safe);
    // Shown only when the keyring has no password for this server.
    let password = adw::PasswordEntryRow::builder().title("Password").visible(false).build();
    group.add(&password);
    body.append(&group);
    let bar = gtk::ProgressBar::new();
    bar.set_visible(false);
    body.append(&bar);
    let status = gtk::Label::new(None);
    status.set_xalign(0.0);
    status.set_wrap(true);
    body.append(&status);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    buttons.set_halign(gtk::Align::Center);
    let start = gtk::Button::with_label("Back Up Now");
    start.add_css_class("suggested-action");
    start.add_css_class("pill");
    start.set_sensitive(waiting > 0);
    let stop = gtk::Button::with_label("Stop");
    stop.add_css_class("pill");
    stop.set_visible(false);
    let remove = gtk::Button::with_label("Stop Using This Server");
    remove.add_css_class("pill");
    buttons.append(&start);
    buttons.append(&stop);
    buttons.append(&remove);
    body.append(&buttons);
    body.append(&note("Backup only adds copies on the server. It never changes or deletes anything there, so a photo you remove here stays in the backup."));

    let halt = Arc::new(AtomicBool::new(false));
    let theirs_halt = halt.clone();
    stop.connect_clicked(move |stop| {
        theirs_halt.store(true, Ordering::Relaxed);
        stop.set_sensitive(false);
    });
    // Closing the window stops the run after the photo in hand.
    let closing = halt.clone();
    dialog.connect_closed(move |_| closing.store(true, Ordering::Relaxed));

    let (theirs, dialog2, body2, target2) = (ui.clone(), dialog.clone(), body.clone(), target.clone());
    let (bar2, status2, stop2, remove2, password2) = (bar.clone(), status.clone(), stop.clone(), remove.clone(), password.clone());
    start.connect_clicked(move |start| {
        let typed = password2.text().to_string();
        halt.store(false, Ordering::Relaxed);
        start.set_sensitive(false);
        remove2.set_sensitive(false);
        stop2.set_visible(true);
        stop2.set_sensitive(true);
        bar2.set_visible(true);
        bar2.set_fraction(0.0);
        status2.set_text("Starting…");
        let (db, target, halt) = (theirs.db.clone(), target2.clone(), halt.clone());
        let (bar, status) = (bar2.clone(), status2.clone());
        let (ui, dialog, body, status3, password, start, stop, remove) =
            (theirs.clone(), dialog2.clone(), body2.clone(), status2.clone(), password2.clone(), start.clone(), stop2.clone(), remove2.clone());
        worker::run(
            move |progress: &dyn Fn((u32, u32))| -> Result<kamome_engine::BackupReport, String> {
                // The password typed just now, or the one in the keyring.
                let secret = if typed.is_empty() { secrets::lookup(&target).ok().flatten() } else { Some(typed.clone()) };
                let Some(secret) = secret else { return Err("no-password".into()) };
                let store = Store::open(&db).map_err(|e| e.to_string())?;
                let report = run_backup(&store, &target, &secret, |n, of| {
                    progress((n, of));
                    !halt.load(Ordering::Relaxed)
                })
                .map_err(|e| e.to_string())?;
                if !typed.is_empty() && report.sent > 0 {
                    let _ = secrets::save(&target, &typed);
                }
                Ok(report)
            },
            move |(n, of): (u32, u32)| {
                bar.set_fraction(if of == 0 { 0.0 } else { n as f64 / of as f64 });
                status.set_text(&format!("{} of {}", count(n), count(of)));
            },
            move |result| {
                backup_line(&ui);
                match result {
                    Ok(report) => {
                        fill_backup(&ui, &dialog, &body);
                        let mut text = format!("{} sent.", plural(report.sent, "photo", "photos"));
                        if report.failed > 0 {
                            text.push_str(&format!(" {} could not be sent.", count(report.failed)));
                        }
                        match report.stopped.as_deref() {
                            Some("stopped") => text.push_str(" Stopped; the rest waits for next time."),
                            Some(why) => text.push_str(&format!(" It stopped early: {why}. The rest waits for next time.")),
                            None => {}
                        }
                        toast(&ui, &text);
                    }
                    Err(e) => {
                        start.set_sensitive(true);
                        remove.set_sensitive(true);
                        stop.set_visible(false);
                        if e == "no-password" {
                            password.set_visible(true);
                            status3.set_text("The keyring has no password for this server. Type it above and press Back Up Now.");
                        } else {
                            status3.set_text(&e);
                        }
                    }
                }
            },
        );
    });

    let (theirs, dialog, body) = (ui.clone(), dialog.clone(), body.clone());
    remove.connect_clicked(move |_| {
        let ask = adw::AlertDialog::new(
            Some("Stop using this server?"),
            Some("Kamome forgets the server and its password. The photos already on the server stay there."),
        );
        ask.add_response("cancel", "Cancel");
        ask.add_response("remove", "Stop Using It");
        ask.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        ask.set_close_response("cancel");
        let (theirs2, dialog, body, target) = (theirs.clone(), dialog.clone(), body.clone(), target.clone());
        ask.connect_response(None, move |_, response| {
            if response != "remove" {
                return;
            }
            if let Err(e) = theirs2.store.remove_backup_target(target.id) {
                toast(&theirs2, &e.to_string());
                return;
            }
            let gone = target.clone();
            worker::run(move |_: &dyn Fn(())| secrets::forget(&gone), |_| {}, |_| {});
            backup_line(&theirs2);
            fill_backup(&theirs2, &dialog, &body);
        });
        ask.present(Some(&theirs.window));
    });
}
