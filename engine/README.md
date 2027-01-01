# Kamome engine

The photo library behind Kamome. This first stage is the library on this
computer; it does no backup and talks to no server.

## What it does

- Looks through the folders you add for photos and videos (JPEG, PNG,
  HEIC, WebP, GIF, TIFF, AVIF, DNG; MOV, MP4). Links are not followed, and
  folders whose name starts with a dot are passed over.
- Reads from each photo when it was taken, where (if it says), its size,
  which way up it is, and the camera. For a video it reads when it was
  made. A file that says nothing is dated by the file itself, and marked
  as such.
- Scans again quickly: a file that has not changed is not opened.
- Knows a photo that was moved or renamed as the same photo, so it keeps
  its albums and its favourite mark. A photo deleted from its folder drops
  out of the lists; if it comes back, so do its albums.
- Lists photos newest first, by year, month or day, by album, favourites
  only, or by words in the file name, the camera or an album's name.
- Albums: make, rename, delete, add photos, remove photos. Deleting an
  album deletes no photo.
- Favourites, and hiding a photo from the lists.
- Memories: photos from this day in earlier years.
- Events: photos grouped into runs taken close together.
- Finds files that are copies of one another.
- Makes thumbnails for the grid, the right way up, in a cache folder.
- Reads HEIC, the iPhone's usual format, through the system's libheif.
- Shows a frame of each video, when the `ffmpeg` program is installed.
- Names the place each photo was taken: the nearest town, its region and
  country. This is worked out on your computer from a list of towns built
  into the engine (from GeoNames); your coordinates are sent nowhere.

## What it never does

It never changes, moves or deletes anything in your photo folders. The
only places it writes are its own database and its thumbnail cache.

## What has and has not been tested

Tested (`cargo test`, 14 tests) on folders of made-up photos: dates,
places, sizes, orientation and cameras read from photos; a video's date; a
file with no details; listing by date, kind and words; years and months;
favourites, hidden photos and albums; memories and events; a photo moved,
deleted, put back, edited and copied; two folders, one of them
unreachable; links out of the folder; and thumbnails, including one turned
upright; two HEIC photos, one taken sideways, read and shown upright; a
frame taken from a video; and place names for Chicago, Paris and open sea.
Each test also checks that nothing was written into the photo
folder.

Also run by hand through `kamome-cli` on a sample folder.

The HEIC test photos were made here with libheif's own encoder. A photo
straight from an iPhone is built differently inside (in tiles, often with
more colour depth), and has not been tried. The test video is a two-second
clip made with ffmpeg; a phone's video has not been tried either.

Not tested: a real photo library, real photos from an iPhone or a camera,
a library of many thousands of photos, and a folder on a network drive.

## Not built yet

- Watching folders for new photos; for now you scan.
- Editing, backup, and import from an iPhone.

## What it needs

To read HEIC photos it uses libheif. On Ubuntu:

    sudo apt install libheif-dev libheif-plugin-libde265 pkg-config

Without the second package, HEIC photos are still listed and dated but
cannot be shown. Videos are shown only if `ffmpeg` is installed
(`sudo apt install ffmpeg`). To build with no HEIC support at all:
`cargo build --no-default-features`.

## Try it

    cargo test

    # a sample folder, so you need not point it at your own photos
    cargo run --example make_sample -- /tmp/kamome-sample
    export KAMOME_DB=/tmp/kamome-try.db KAMOME_CACHE=/tmp/kamome-cache
    cargo run --bin kamome-cli -- add /tmp/kamome-sample
    cargo run --bin kamome-cli -- scan
    cargo run --bin kamome-cli -- years
    cargo run --bin kamome-cli -- list 2026-07
    cargo run --bin kamome-cli -- events
    cargo run --bin kamome-cli -- thumbs

Without `KAMOME_DB` and `KAMOME_CACHE`, the library is kept in
`~/.local/share/kamome/kamome.db` and thumbnails in `~/.cache/kamome`.
