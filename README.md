# Kamome

A photos app for GNOME: your photo library, with backup to the service you
choose. Kamome means seagull. It is one of a family with
[Hato](https://github.com/Valkyrii070/Hato) (mail),
[Kotori](https://github.com/Valkyrii070/Kotori) (calendar) and Suzume
(phone link).

## Where it stands

- `engine/`: the photo library, in Rust. It finds the photos and videos in
  your folders, reads when and where each was taken, names the place,
  keeps albums and favourites, imports from a phone or folder, and backs
  up to Nextcloud or your own server. It is tested against made-up photos
  and a test server; it has not been run on a real library, a real iPhone
  or a real Nextcloud yet. See `engine/README.md`.
- The app (GTK4 and libadwaita) comes next.
- Backup to Google Drive and OneDrive is not built: each needs the app
  registered with Google or Microsoft first.

## Your photos are safe

The engine never changes, moves or deletes anything in your photo folders.
The one thing it writes there is a new photo you import, and it never
writes over a file to do it. Import only reads the phone. Backup only adds
to the server. What the engine knows about your photos is kept in a
database of its own, and thumbnails in a cache folder of its own.

## Licence

GPL-3.0-or-later. See `LICENSE`.
