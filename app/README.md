# Kamome, the app

The window for the photo library in `../engine`, in GTK4 and libadwaita.

![The library](screenshots/library.png)

| One photo | Events | Dark |
| --- | --- | --- |
| ![One photo](screenshots/photo.png) | ![Events](screenshots/events.png) | ![Dark](screenshots/dark.png) |

The photos in these pictures are drawings made for testing.

## What works

- First run: pick your Pictures folder or another one. The folder is only
  read.
- The library by day, with the place under each day; by year, by month and
  by event; and more photos coming in as you scroll.
- The year island: step through the years and jump to a month.
- One photo at a time, with its details; arrow keys step, Escape goes back.
  A video shows a frame and opens in your video player.
- Favourites, albums, memories ("on this day"), and search by file name,
  camera, place and album.
- Import from a plugged-in phone or camera, or from a folder.
- Backup to Nextcloud or another WebDAV server. The password is kept in
  the GNOME keyring.
- Light and dark, and a narrow window.

## Checked

Run on a virtual display with a made-up library, a made-up phone folder and
a small test server, each result confirmed on disk or on the server:
every view; opening and stepping through photos; marking a favourite;
making an album from a photo; memories; a month; search; loading more
while scrolling; import (3 copied, the phone folder untouched); backup set
up with a wrong password (refused, nothing kept) and the right one, a full
backup (every file on the server the same as in the library), and removing
the server (keyring item gone); first run; dark; narrow.

## Not checked

- A real GNOME desktop, a real photo library, a real iPhone, a real
  Nextcloud.
- "Use my Pictures folder" (there is no Pictures folder on the test
  machine) and the folder choosers, which need a desktop.
- Playing a video, stopping a backup part way from the window, and typing
  the password when the keyring has none.
- A large library. Thumbnails are made as they are needed, so the first
  look at a big folder will take a while.

## Not built yet

- Selecting several photos at once; removing, hiding or sharing a photo.
- Renaming and deleting albums (the engine can; the window cannot yet).
- Editing, slideshows, preferences.
- Backup running by itself; for now you press Back Up Now.
- Google Drive and OneDrive.

## Install

On Ubuntu 24.04 or later:

    sudo apt install libgtk-4-dev libadwaita-1-dev libheif-dev libheif-plugin-libde265 ffmpeg pkg-config
    ./install.sh

It installs for your user only. `ffmpeg` is for video thumbnails and
`libheif-plugin-libde265` for iPhone photos; Kamome runs without them but
cannot show those.
