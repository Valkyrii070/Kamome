# Kamome

A photos app for GNOME: your photo library, with backup to the service you
choose. Kamome means seagull. It is one of a family with
[Hato](https://github.com/Valkyrii070/Hato) (mail),
[Kotori](https://github.com/Valkyrii070/Kotori) (calendar) and Suzume
(phone link).

## Where it stands

- `engine/`: the photo library, in Rust. It finds the photos and videos in
  your folders, reads when and where each was taken, and keeps albums and
  favourites. It is tested against made-up photos; it has not been run on
  a real library yet. See `engine/README.md`.
- The app (GTK4 and libadwaita) comes next.
- Backup (Google Drive, OneDrive, Nextcloud, your own server) and import
  from an iPhone come after that.

## Your photos are only read

The engine never changes, moves or deletes anything in your photo folders.
What it knows about your photos is kept in a database of its own, and
thumbnails in a cache folder of its own.

## Licence

GPL-3.0-or-later. See `LICENSE`.
