use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use chrono::{FixedOffset, NaiveDate};

use super::*;
use crate::disk::testing::TestDisk;
use crate::views::{Sort, SortBy, View};

// The files in `assets/details` are small real files. The photos were made
// with ImageMagick and given their camera notes by ExifTool; the videos
// were made by FFmpeg. None was written by Lightfolder's own code, so
// these tests check the reading against other programs' writing.
const CAMERA_JPG: &[u8] = include_bytes!("../../assets/details/camera.jpg");
const PHONE_JPG: &[u8] = include_bytes!("../../assets/details/phone.jpg");
const DIGITISED_JPG: &[u8] = include_bytes!("../../assets/details/digitised.jpg");
const PLAIN_JPG: &[u8] = include_bytes!("../../assets/details/plain.jpg");
const PICTURE_PNG: &[u8] = include_bytes!("../../assets/details/picture.png");
const PICTURE_GIF: &[u8] = include_bytes!("../../assets/details/picture.gif");
const PICTURE_BMP: &[u8] = include_bytes!("../../assets/details/picture.bmp");
const PICTURE_WEBP: &[u8] = include_bytes!("../../assets/details/picture.webp");
const SCAN_TIF: &[u8] = include_bytes!("../../assets/details/scan.tif");
const RAW_DNG: &[u8] = include_bytes!("../../assets/details/raw.dng");
const CLIP_MP4: &[u8] = include_bytes!("../../assets/details/clip.mp4");
const CLIP_MKV: &[u8] = include_bytes!("../../assets/details/clip.mkv");
const CLIP_AVI: &[u8] = include_bytes!("../../assets/details/clip.avi");
const UNSET_CLOCK_MP4: &[u8] = include_bytes!("../../assets/details/unset-clock.mp4");

/// Every test reads as if this computer's clocks were an hour ahead of
/// universal time.
fn zone() -> Zone {
    Zone::Fixed(FixedOffset::east_opt(3600).unwrap())
}

/// A date and time of day as the index keeps it.
fn wall_clock(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> i64 {
    NaiveDate::from_ymd_opt(year, month, day)
        .unwrap()
        .and_hms_opt(hour, minute, second)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

/// What is read from a file with these contents and this name.
fn details_of(name: &str, contents: &[u8]) -> FileDetails {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, contents).unwrap();
    Reader::default()
        .read(&File::open(path).unwrap(), name, zone())
        .unwrap()
}

#[test]
fn a_camera_photo_gives_up_everything_the_camera_wrote() {
    let details = details_of("camera.jpg", CAMERA_JPG);

    assert_eq!(
        details,
        FileDetails {
            date: Some((wall_clock(2019, 3, 12, 14, 5, 9), DateSource::Taken)),
            width: Some(60),
            height: Some(40),
            orientation: Some(6),
            duration_ms: None,
            camera_make: Some("Canon".into()),
            camera_model: Some("Canon EOS 5D Mark II".into()),
            lens: Some("EF24-105mm f/4L IS USM".into()),
            exposure_s: Some(1.0 / 250.0),
            f_number: Some(2.8),
            iso: Some(100),
            focal_length_mm: Some(50.0),
            latitude: Some(38.7223),
            longitude: Some(-9.1393),
        }
    );
}

#[test]
fn a_date_taken_is_the_time_of_day_where_the_photo_was_taken() {
    // The phone notes that its clock was nine hours ahead. The date taken
    // is still what that clock showed: half past nine in the morning.
    let details = details_of("phone.jpg", PHONE_JPG);

    assert_eq!(
        details.date,
        Some((wall_clock(2021, 8, 1, 9, 30, 0), DateSource::Taken))
    );
    assert_eq!(details.camera_model.as_deref(), Some("iPhone 12"));
    assert_eq!(details.exposure_s, Some(1.0 / 3.0));
    assert_eq!(details.f_number, Some(1.6));
    assert_eq!(details.iso, Some(640));
    assert_eq!(details.focal_length_mm, Some(4.2));
    // South and west are below zero.
    assert_eq!(
        (details.latitude, details.longitude),
        (Some(-33.8568), Some(151.2153))
    );
    assert_eq!(details.lens, None);
    assert_eq!(details.orientation, None);
}

#[test]
fn the_date_a_photo_was_stored_stands_in_for_a_missing_date_taken() {
    let details = details_of("digitised.jpg", DIGITISED_JPG);

    // Not the "last changed" date, 2022, which editing moves.
    assert_eq!(
        details.date,
        Some((wall_clock(2001, 2, 3, 4, 5, 6), DateSource::Taken))
    );
    // Padding around a name is dropped.
    assert_eq!(details.camera_make.as_deref(), Some("NIKON CORPORATION"));
    // A position of zero north, zero east means the camera did not know.
    assert_eq!((details.latitude, details.longitude), (None, None));
}

#[test]
fn a_picture_with_no_camera_notes_still_gives_its_size() {
    for (name, contents, size) in [
        ("plain.jpg", PLAIN_JPG, (60, 40)),
        ("picture.png", PICTURE_PNG, (30, 20)),
        ("picture.gif", PICTURE_GIF, (30, 20)),
        ("picture.bmp", PICTURE_BMP, (30, 20)),
        ("picture.webp", PICTURE_WEBP, (30, 20)),
    ] {
        let details = details_of(name, contents);

        assert_eq!(
            details,
            FileDetails {
                width: Some(size.0),
                height: Some(size.1),
                ..FileDetails::default()
            },
            "{name}"
        );
    }
}

#[test]
fn a_scan_gives_its_date_and_the_size_of_the_picture_itself() {
    let details = details_of("scan.tif", SCAN_TIF);

    assert_eq!(
        details.date,
        Some((wall_clock(1998, 7, 15, 10, 0, 0), DateSource::Taken))
    );
    assert_eq!(details.camera_model.as_deref(), Some("Perfection"));
    assert_eq!((details.width, details.height), (Some(30), Some(20)));
}

#[test]
fn a_camera_raw_file_gives_the_size_the_camera_wrote_down() {
    // The file itself holds a small 30 by 20 preview, as RAW files do.
    let details = details_of("raw.dng", RAW_DNG);

    assert_eq!(
        details.date,
        Some((wall_clock(2015, 5, 5, 5, 5, 5), DateSource::Taken))
    );
    assert_eq!(details.camera_make.as_deref(), Some("SONY"));
    assert_eq!(details.lens.as_deref(), Some("FE 24-70mm F2.8 GM"));
    assert_eq!((details.width, details.height), (Some(6000), Some(4000)));
    assert_eq!(details.orientation, Some(8));
}

#[test]
fn a_fujifilm_raw_file_gives_no_size_because_the_one_written_down_is_the_previews() {
    // Any file with camera notes will do: the rule goes by the name.
    let details = details_of("DSCF0001.RAF", CAMERA_JPG);

    assert_eq!((details.width, details.height), (None, None));
    assert_eq!(
        details.camera_model.as_deref(),
        Some("Canon EOS 5D Mark II")
    );
}

#[test]
fn a_video_gives_its_recording_date_length_and_size() {
    for (name, contents) in [("clip.mp4", CLIP_MP4), ("clip.mkv", CLIP_MKV)] {
        let details = details_of(name, contents);

        assert_eq!(
            details,
            FileDetails {
                // Recorded at 10:20:30 universal time, which a clock an
                // hour ahead showed as 11:20:30.
                date: Some((wall_clock(2020, 7, 4, 11, 20, 30), DateSource::Recorded)),
                width: Some(64),
                height: Some(36),
                duration_ms: Some(2000),
                ..FileDetails::default()
            },
            "{name}"
        );
    }
}

#[test]
fn a_video_from_a_camera_whose_clock_was_never_set_has_no_date() {
    let details = details_of("unset-clock.mp4", UNSET_CLOCK_MP4);

    assert_eq!(details.date, None);
    assert_eq!(details.duration_ms, Some(2000));
}

#[test]
fn files_that_are_not_understood_give_no_details_and_no_error() {
    let mut cut_short = CAMERA_JPG[..200].to_vec();
    cut_short.extend_from_slice(&[0xFF; 50]);
    let mut muddled = CAMERA_JPG.to_vec();
    for byte in muddled.iter_mut().skip(20).step_by(3) {
        *byte = byte.wrapping_mul(31).wrapping_add(7);
    }
    for (name, contents) in [
        ("clip.avi", CLIP_AVI),
        ("empty.jpg", &[][..]),
        ("text.jpg", b"not a picture at all"),
        ("cut-short.jpg", &cut_short),
        ("muddled.jpg", &muddled),
        ("cut-short.mp4", &CLIP_MP4[..300]),
        ("placeholder.heic", b"Lightfolder generated placeholder\n"),
        // A video's contents under a photo's name.
        ("really-a-video.png", CLIP_MP4),
    ] {
        let details = details_of(name, contents);

        assert_eq!(details.camera_model, None, "{name}");
        assert_eq!(details.lens, None, "{name}");
    }
}

#[test]
fn a_jpeg_gives_its_size_however_much_comes_before_it() {
    // Phones put long sections ahead of the picture: here, 600 KB of them.
    let mut long = PLAIN_JPG[..2].to_vec();
    for _ in 0..10 {
        long.extend_from_slice(&[0xFF, 0xE2, 0xEA, 0x62]);
        long.extend(std::iter::repeat_n(0x55, 60_000));
    }
    long.extend_from_slice(&PLAIN_JPG[2..]);

    let details = details_of("long.jpg", &long);

    assert_eq!((details.width, details.height), (Some(60), Some(40)));
}

#[test]
fn only_the_first_part_of_a_file_is_read() {
    // A scan whose notes are 40 MB in, past the end of what is looked at.
    let mut far: Vec<u8> = b"II*\0".to_vec();
    far.extend_from_slice(&(40u32 * 1024 * 1024).to_le_bytes());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("far.dng");
    let file = File::create(&path).unwrap();
    file.set_len(41 * 1024 * 1024).unwrap();
    drop(file);
    let mut file = File::options().write(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &far).unwrap();
    drop(file);

    let file = File::open(&path).unwrap();
    let details = Reader::default().read(&file, "far.dng", zone()).unwrap();

    assert_eq!(details, FileDetails::default());
    // The file was left at, or before, the limit: no more was read.
    let reached = std::io::Seek::stream_position(&mut &file).unwrap();
    assert!(reached <= 4 * 1024 * 1024, "read up to byte {reached}");
}

#[test]
fn cameras_are_named_the_way_people_say_them() {
    for (make, model, name) in [
        (
            Some("Canon"),
            Some("Canon EOS 5D Mark II"),
            Some("Canon EOS 5D Mark II"),
        ),
        (
            Some("NIKON CORPORATION"),
            Some("NIKON D750"),
            Some("NIKON D750"),
        ),
        (Some("SONY"), Some("ILCE-7M3"), Some("SONY ILCE-7M3")),
        (Some("Apple"), Some("iPhone 12"), Some("Apple iPhone 12")),
        (Some("Epson"), None, Some("Epson")),
        (None, Some("Perfection"), Some("Perfection")),
        (None, None, None),
    ] {
        assert_eq!(camera_name(make, model).as_deref(), name);
    }
}

struct Fixture {
    folder: tempfile::TempDir,
    library: Arc<Library>,
    disk: Arc<TestDisk>,
    progress: Arc<Mutex<Vec<Progress>>>,
}

impl Fixture {
    /// A library folder holding the given files, scanned. Each file's
    /// modified time is as many days after 1 January 2020, universal time,
    /// as its place in the list.
    fn new(files: &[(&str, &[u8])]) -> Fixture {
        let folder = tempfile::tempdir().unwrap();
        let photos = folder.path().join("Photos");
        for (day, (name, contents)) in files.iter().enumerate() {
            let path = photos.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, contents).unwrap();
            set_modified(&path, 1_577_836_800 + day as u64 * 86_400);
        }
        let library = Library::open(&folder.path().join("index.db"), Arc::new(|| {})).unwrap();
        library.add_folder(&photos).unwrap();
        library.wait_for_scans();
        Fixture {
            folder,
            library,
            disk: Arc::new(TestDisk::default()),
            progress: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join("Photos").join(name)
    }

    fn reader(&self, background: bool) -> Arc<MetadataReader> {
        let progress = self.progress.clone();
        MetadataReader::start(
            self.library.clone(),
            Arc::new(move |latest| progress.lock().unwrap().push(latest)),
            MetadataOptions {
                workers: 1,
                background,
                disk: self.disk.clone(),
                zone: zone(),
                batch: 1,
                replan_after: Duration::ZERO,
            },
        )
        .unwrap()
    }

    fn id(&self, name: &str) -> u32 {
        self.library
            .index
            .read(|connection| {
                connection.query_row("SELECT id FROM items WHERE name = ?1", [name], |row| {
                    row.get(0)
                })
            })
            .unwrap()
    }

    fn folder_id(&self, rel_path: &str) -> i64 {
        self.library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT id FROM folders WHERE rel_path = ?1",
                    [rel_path],
                    |row| row.get(0),
                )
            })
            .unwrap()
    }

    /// Whether the index says the item's file has been read.
    fn is_read(&self, name: &str) -> bool {
        self.library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT meta_state FROM items WHERE name = ?1",
                    [name],
                    |row| row.get::<_, i64>(0),
                )
            })
            .unwrap()
            == 1
    }

    fn names_by(&self, by: SortBy, descending: bool) -> Vec<String> {
        let ids = self
            .library
            .view_items(View::All, Sort { by, descending })
            .unwrap();
        self.library
            .item_details(&ids)
            .unwrap()
            .into_iter()
            .map(|item| item.name)
            .collect()
    }
}

fn set_modified(path: &Path, seconds_since_1970: u64) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds_since_1970))
        .unwrap();
}

#[test]
fn the_whole_library_is_read_in_the_background() {
    let fixture = Fixture::new(&[
        ("camera.jpg", CAMERA_JPG),
        ("plain.jpg", PLAIN_JPG),
        ("clip.mp4", CLIP_MP4),
        ("clip.avi", CLIP_AVI),
    ]);
    let reader = fixture.reader(true);

    reader.wait_until_idle();

    for name in ["camera.jpg", "plain.jpg", "clip.mp4", "clip.avi"] {
        assert!(fixture.is_read(name), "{name}");
    }
    assert_eq!(reader.progress(), Progress { done: 4, total: 4 });
    assert_eq!(
        fixture.progress.lock().unwrap().last(),
        Some(&Progress { done: 4, total: 4 })
    );
    let mut opened = fixture.disk.opened();
    opened.sort();
    assert_eq!(opened, ["camera.jpg", "clip.avi", "clip.mp4", "plain.jpg"]);
    assert_eq!(
        reader.tally().unwrap(),
        Tally {
            taken: 1,
            recorded: 1,
            modified: 2,
            not_read: 0
        }
    );
    reader.shutdown();
}

#[test]
fn properties_show_what_was_read_the_right_way_up() {
    let fixture = Fixture::new(&[("camera.jpg", CAMERA_JPG)]);
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    let properties = reader
        .properties(fixture.id("camera.jpg"))
        .unwrap()
        .unwrap();

    assert_eq!(
        properties,
        ItemProperties {
            id: fixture.id("camera.jpg"),
            name: "camera.jpg".into(),
            kind: MediaKind::Photo,
            folder: dunce::canonicalize(fixture.folder.path())
                .unwrap()
                .join("Photos")
                .display()
                .to_string(),
            size: CAMERA_JPG.len() as u64,
            details: DetailsState::Read,
            date_ms: wall_clock(2019, 3, 12, 14, 5, 9),
            date_source: DateSource::Taken,
            // Stored 60 wide and 40 high, with a note that the camera was
            // held on its side.
            width: Some(40),
            height: Some(60),
            duration_ms: None,
            camera: Some("Canon EOS 5D Mark II".into()),
            lens: Some("EF24-105mm f/4L IS USM".into()),
            exposure_seconds: Some(1.0 / 250.0),
            f_number: Some(2.8),
            iso: Some(100),
            focal_length_mm: Some(50.0),
            latitude: Some(38.7223),
            longitude: Some(-9.1393),
        }
    );
    assert_eq!(reader.properties(4_000_000).unwrap(), None);
    reader.shutdown();
}

#[test]
fn a_file_with_no_date_of_its_own_goes_by_its_modified_time() {
    let fixture = Fixture::new(&[("plain.jpg", PLAIN_JPG), ("clip.avi", CLIP_AVI)]);
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    let photo = reader.properties(fixture.id("plain.jpg")).unwrap().unwrap();
    let video = reader.properties(fixture.id("clip.avi")).unwrap().unwrap();

    // Midnight universal time, on a clock an hour ahead.
    assert_eq!(
        (photo.date_ms, photo.date_source),
        (wall_clock(2020, 1, 1, 1, 0, 0), DateSource::Modified)
    );
    assert_eq!(
        (video.date_ms, video.date_source),
        (wall_clock(2020, 1, 2, 1, 0, 0), DateSource::Modified)
    );
    assert_eq!(video.kind, MediaKind::Video);
    assert_eq!((video.width, video.duration_ms), (None, None));
    reader.shutdown();
}

#[test]
fn the_item_asked_about_is_read_there_and_then() {
    let fixture = Fixture::new(&[("camera.jpg", CAMERA_JPG), ("plain.jpg", PLAIN_JPG)]);
    // No background work: nothing is read until it is asked for.
    let reader = fixture.reader(false);

    let properties = reader
        .properties(fixture.id("camera.jpg"))
        .unwrap()
        .unwrap();

    assert_eq!(properties.details, DetailsState::Read);
    assert_eq!(properties.camera.as_deref(), Some("Canon EOS 5D Mark II"));
    assert!(fixture.is_read("camera.jpg"));
    assert!(!fixture.is_read("plain.jpg"));
    // Asking again reads nothing.
    reader.properties(fixture.id("camera.jpg")).unwrap();
    assert_eq!(fixture.disk.opened(), ["camera.jpg"]);
    reader.shutdown();
}

#[test]
fn details_are_kept_between_runs_and_no_file_is_read_twice() {
    let fixture = Fixture::new(&[("camera.jpg", CAMERA_JPG), ("clip.mp4", CLIP_MP4)]);
    let reader = fixture.reader(true);
    reader.wait_until_idle();
    reader.shutdown();
    assert_eq!(fixture.disk.opened().len(), 2);

    // The app is opened again.
    let again = Fixture {
        library: Library::open(&fixture.folder.path().join("index.db"), Arc::new(|| {})).unwrap(),
        disk: Arc::new(TestDisk::default()),
        progress: Arc::new(Mutex::new(Vec::new())),
        folder: fixture.folder,
    };
    let reader = again.reader(true);
    reader.wait_until_idle();

    assert!(again.disk.opened().is_empty());
    assert_eq!(reader.progress(), Progress { done: 2, total: 2 });
    let properties = reader.properties(again.id("clip.mp4")).unwrap().unwrap();
    assert_eq!(properties.duration_ms, Some(2000));
    assert_eq!(properties.date_source, DateSource::Recorded);
    reader.shutdown();
}

#[test]
fn a_cloud_only_file_is_never_opened_and_is_read_once_downloaded() {
    let fixture = Fixture::new(&[("camera.jpg", CAMERA_JPG), ("plain.jpg", PLAIN_JPG)]);
    fixture.disk.mark_cloud_only("camera.jpg");
    let camera = fixture.id("camera.jpg");
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    // In the background, on screen, and when asked about: never opened.
    reader.look_at(&[camera], None).unwrap();
    reader.wait_until_idle();
    let properties = reader.properties(camera).unwrap().unwrap();
    assert_eq!(fixture.disk.opened(), ["plain.jpg"]);
    assert!(!fixture.is_read("camera.jpg"));
    assert_eq!(properties.details, DetailsState::Cloud);
    // What is known without opening the file is still shown.
    assert_eq!(properties.size, CAMERA_JPG.len() as u64);
    assert_eq!(
        (properties.date_ms, properties.date_source),
        (wall_clock(2020, 1, 1, 1, 0, 0), DateSource::Modified)
    );
    assert_eq!(properties.camera, None);
    // The rest of the library is done; the cloud-only file is not waited for.
    assert_eq!(reader.progress(), Progress { done: 2, total: 2 });
    assert_eq!(reader.tally().unwrap().not_read, 1);

    // The library changing does not get it opened either.
    reader.library_changed();
    reader.wait_until_idle();
    assert_eq!(fixture.disk.opened(), ["plain.jpg"]);

    // The file arrives on this computer. It is read the next time it is
    // on screen.
    fixture.disk.download("camera.jpg");
    reader.look_at(&[camera], None).unwrap();
    reader.wait_until_idle();
    assert!(fixture.is_read("camera.jpg"));
    let properties = reader.properties(camera).unwrap().unwrap();
    assert_eq!(properties.details, DetailsState::Read);
    assert_eq!(properties.date_source, DateSource::Taken);
    assert_eq!(fixture.disk.opened(), ["plain.jpg", "camera.jpg"]);
    reader.shutdown();
}

#[test]
fn a_downloaded_file_is_read_when_its_properties_are_asked_for() {
    let fixture = Fixture::new(&[("camera.jpg", CAMERA_JPG)]);
    fixture.disk.mark_cloud_only("camera.jpg");
    let camera = fixture.id("camera.jpg");
    let reader = fixture.reader(true);
    reader.wait_until_idle();
    assert_eq!(
        reader.properties(camera).unwrap().unwrap().details,
        DetailsState::Cloud
    );

    fixture.disk.download("camera.jpg");
    let properties = reader.properties(camera).unwrap().unwrap();

    assert_eq!(properties.details, DetailsState::Read);
    assert_eq!(properties.camera.as_deref(), Some("Canon EOS 5D Mark II"));
    assert!(fixture.is_read("camera.jpg"));
    reader.shutdown();
}

#[test]
fn a_file_that_cannot_be_read_is_tried_again_after_the_library_changes() {
    let fixture = Fixture::new(&[("camera.jpg", CAMERA_JPG)]);
    let camera = fixture.id("camera.jpg");
    fs::remove_file(fixture.path("camera.jpg")).unwrap();
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    assert!(!fixture.is_read("camera.jpg"));
    assert_eq!(
        reader.properties(camera).unwrap().unwrap().details,
        DetailsState::Unreadable
    );
    // Not tried over and over while nothing has changed.
    reader.wait_until_idle();
    assert_eq!(fixture.disk.opened().len(), 2);

    // The drive comes back.
    fs::write(fixture.path("camera.jpg"), CAMERA_JPG).unwrap();
    set_modified(&fixture.path("camera.jpg"), 1_577_836_800);
    reader.library_changed();
    reader.wait_until_idle();

    assert!(fixture.is_read("camera.jpg"));
    reader.shutdown();
}

#[test]
fn a_changed_file_is_read_again() {
    let fixture = Fixture::new(&[("photo.jpg", PLAIN_JPG)]);
    let photo = fixture.id("photo.jpg");
    let reader = fixture.reader(true);
    reader.wait_until_idle();
    assert_eq!(reader.properties(photo).unwrap().unwrap().camera, None);

    // The file is replaced, and a new scan of the folder finds it changed.
    fs::write(fixture.path("photo.jpg"), CAMERA_JPG).unwrap();
    let library_folder = fixture.library.snapshot().unwrap().library_folders[0].id;
    fixture.library.rescan_for_tests(library_folder);
    fixture.library.wait_for_scans();
    assert!(!fixture.is_read("photo.jpg"));
    reader.library_changed();
    reader.wait_until_idle();

    let properties = reader.properties(photo).unwrap().unwrap();
    assert_eq!(properties.camera.as_deref(), Some("Canon EOS 5D Mark II"));
    assert_eq!(properties.date_source, DateSource::Taken);
    reader.shutdown();
}

/// The older kinds of video say nothing of their length where the reader
/// looks. The program that makes their thumbnails finds it and writes it
/// to the index, before or after the file's details are read.
#[test]
fn a_video_length_found_while_making_its_thumbnail_is_kept_until_the_file_changes() {
    let fixture = Fixture::new(&[("clip.avi", CLIP_AVI), ("clip.mp4", CLIP_MP4)]);
    let (avi, mp4) = (fixture.id("clip.avi"), fixture.id("clip.mp4"));
    let set_length = |id: u32, length_ms: i64| {
        fixture
            .library
            .index
            .write(move |transaction| {
                transaction.execute(
                    "UPDATE items SET duration_ms = ?1 WHERE id = ?2",
                    params![length_ms, id],
                )?;
                Ok(())
            })
            .unwrap();
    };
    set_length(avi, 7_000);
    set_length(mp4, 7_000);
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    // Kept where the file gives none; replaced where the file gives one.
    let length_of = |id: u32| reader.properties(id).unwrap().unwrap().duration_ms;
    assert_eq!(length_of(avi), Some(7_000));
    assert_eq!(length_of(mp4), Some(2_000));

    // The file is replaced by another: the old length no longer holds.
    fs::write(fixture.path("clip.avi"), b"another video altogether").unwrap();
    let library_folder = fixture.library.snapshot().unwrap().library_folders[0].id;
    fixture.library.rescan_for_tests(library_folder);
    fixture.library.wait_for_scans();
    reader.library_changed();
    reader.wait_until_idle();
    assert_eq!(length_of(avi), None);
    assert_eq!(length_of(mp4), Some(2_000));
    reader.shutdown();
}

#[test]
fn details_of_a_file_that_changed_while_it_was_read_are_not_kept() {
    let fixture = Fixture::new(&[("photo.jpg", CAMERA_JPG)]);
    let reader = fixture.reader(false);
    let row = reader.rows(&[fixture.id("photo.jpg")]).unwrap().remove(0);
    let mut found = reader.found(&row, FileDetails::default());
    // The index has since been told of a different file.
    found.size += 1;

    reader.save(vec![found]).unwrap();

    assert!(!fixture.is_read("photo.jpg"));
    reader.shutdown();
}

#[test]
fn tiles_on_screen_go_first_then_the_open_folder_then_newest_folders() {
    let mut files: Vec<(String, &[u8])> = Vec::new();
    for folder in ["old", "middle", "new"] {
        for number in 1..=3 {
            files.push((format!("{folder}/{folder}{number}.jpg"), PLAIN_JPG));
        }
    }
    let files: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(name, contents)| (name.as_str(), *contents))
        .collect();
    let fixture = Fixture::new(&files);

    // The one worker starts on the newest folder and is held there.
    fixture.disk.hold();
    let reader = fixture.reader(true);
    while fixture.disk.opened().is_empty() {
        thread::sleep(Duration::from_millis(1));
    }
    // The window opens the old folder, showing its third photo.
    reader
        .look_at(&[fixture.id("old3.jpg")], Some(fixture.folder_id("old")))
        .unwrap();
    fixture.disk.release();
    reader.wait_until_idle();

    let opened = fixture.disk.opened();
    // "old3.jpg" is in the folder "old".
    let folders: Vec<&str> = opened
        .iter()
        .map(|name| name.split(|c: char| c.is_ascii_digit()).next().unwrap())
        .collect();
    assert_eq!(
        folders,
        [
            "new", // already under way
            "old", "old", "old", // the open folder
            "new", "new", // then the newest folder
            "middle", "middle", "middle",
        ]
    );
    // Within the open folder, the tile on screen comes first.
    assert_eq!(opened[1], "old3.jpg");
    reader.shutdown();
}

#[test]
fn photos_found_later_join_the_background_work() {
    let fixture = Fixture::new(&[("a/camera.jpg", CAMERA_JPG)]);
    let reader = fixture.reader(true);
    reader.wait_until_idle();
    assert_eq!(reader.progress(), Progress { done: 1, total: 1 });

    let more = fixture.folder.path().join("More");
    fs::create_dir_all(&more).unwrap();
    fs::write(more.join("phone.jpg"), PHONE_JPG).unwrap();
    fixture.library.add_folder(&more).unwrap();
    fixture.library.wait_for_scans();
    reader.library_changed();
    reader.wait_until_idle();

    assert!(fixture.is_read("phone.jpg"));
    assert_eq!(reader.progress(), Progress { done: 2, total: 2 });
    assert_eq!(fixture.disk.opened(), ["camera.jpg", "phone.jpg"]);
    reader.shutdown();
}

#[test]
fn sorting_by_date_goes_by_the_date_taken_once_it_is_known() {
    // In order of modified time: camera, phone, plain, clip.
    let fixture = Fixture::new(&[
        ("camera.jpg", CAMERA_JPG),
        ("phone.jpg", PHONE_JPG),
        ("plain.jpg", PLAIN_JPG),
        ("clip.mp4", CLIP_MP4),
    ]);

    // Before anything has been read, the modified times are all there is.
    assert_eq!(
        fixture.names_by(SortBy::Date, false),
        ["camera.jpg", "phone.jpg", "plain.jpg", "clip.mp4"]
    );

    let reader = fixture.reader(true);
    reader.wait_until_idle();

    // Taken in March 2019, modified in January 2020, recorded in July
    // 2020, taken in August 2021.
    assert_eq!(
        fixture.names_by(SortBy::Date, false),
        ["camera.jpg", "plain.jpg", "clip.mp4", "phone.jpg"]
    );
    assert_eq!(
        fixture.names_by(SortBy::Date, true),
        ["phone.jpg", "clip.mp4", "plain.jpg", "camera.jpg"]
    );
    reader.shutdown();
}

/// The date of each folder in the library, by its path below the library
/// folder.
fn folder_dates(library: &Library) -> Vec<(String, Option<i64>)> {
    library.snapshot().unwrap().library_folders[0]
        .folders
        .iter()
        .map(|folder| (folder.rel_path.clone(), folder.date_ms))
        .collect()
}

#[test]
fn a_folder_is_dated_by_its_newest_item() {
    // In order of modified time, a day apart from 1 January 2020.
    let fixture = Fixture::new(&[
        ("Trip/a.jpg", CAMERA_JPG),
        ("Trip/b.jpg", CAMERA_JPG),
        ("Trip/c.jpg", PHONE_JPG),
        ("Scans/plain.jpg", PLAIN_JPG),
    ]);

    // Before anything has been read, the modified times are all there is,
    // as this computer's clock shows them.
    let here = i64::from(chrono::Local::now().offset().local_minus_utc()) * 1000;
    let day = 86_400_000;
    let new_year = wall_clock(2020, 1, 1, 0, 0, 0) + here;
    assert_eq!(
        folder_dates(&fixture.library),
        [
            ("Scans".to_owned(), Some(new_year + 3 * day)),
            ("Trip".to_owned(), Some(new_year + 2 * day)),
        ]
    );

    let reader = fixture.reader(true);
    reader.wait_until_idle();

    // Two of the three photos of the trip were taken in March 2019 and
    // the third in August 2021: the folder goes by the newest. The scan
    // holds no date, so it goes by its modified time, on a clock an hour
    // ahead.
    assert_eq!(
        folder_dates(&fixture.library),
        [
            ("Scans".to_owned(), Some(wall_clock(2020, 1, 4, 1, 0, 0))),
            ("Trip".to_owned(), Some(wall_clock(2021, 8, 1, 9, 30, 0))),
        ]
    );
    reader.shutdown();
}

#[test]
fn photos_taken_at_the_same_moment_stay_in_name_order() {
    let fixture = Fixture::new(&[
        ("burst_3.jpg", CAMERA_JPG),
        ("burst_1.jpg", CAMERA_JPG),
        ("burst_2.jpg", CAMERA_JPG),
    ]);
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    assert_eq!(
        fixture.names_by(SortBy::Date, false),
        ["burst_1.jpg", "burst_2.jpg", "burst_3.jpg"]
    );
    reader.shutdown();
}
