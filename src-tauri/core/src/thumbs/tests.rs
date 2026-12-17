use std::fs::{self, File};
use std::io;
use std::time::{Duration, UNIX_EPOCH};

use image::{ImageFormat, Rgb, RgbImage};

use super::video::testing::clip;
use super::*;
use crate::disk::testing::TestDisk;

struct Fixture {
    folder: tempfile::TempDir,
    library: Arc<Library>,
    disk: Arc<TestDisk>,
    /// The program that opens videos, for the tests that have videos.
    video: Option<Arc<VideoHelper>>,
    events: Arc<Mutex<Vec<ThumbEvent>>>,
    /// What counts as a giant picture and the most memory one may take,
    /// if not this computer's own.
    picture_limits: Option<(u64, u64)>,
}

fn picture(width: u32, height: u32, colour: [u8; 3]) -> Vec<u8> {
    let mut bytes = io::Cursor::new(Vec::new());
    RgbImage::from_pixel(width, height, Rgb(colour))
        .write_to(&mut bytes, ImageFormat::Jpeg)
        .unwrap();
    bytes.into_inner()
}

impl Fixture {
    /// A library folder holding the given files, scanned.
    fn new(files: &[(&str, Vec<u8>)]) -> Fixture {
        let folder = tempfile::tempdir().unwrap();
        let photos = folder.path().join("Photos");
        for (name, contents) in files {
            let path = photos.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        let library = Library::open(&folder.path().join("index.db"), Arc::new(|| {})).unwrap();
        library.add_folder(&photos).unwrap();
        library.wait_for_scans();
        Fixture {
            folder,
            library,
            disk: Arc::new(TestDisk::default()),
            video: None,
            picture_limits: None,
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Gives the thumbnailers made from here on the program that opens
    /// videos. False if this computer has none, in which case the test is
    /// skipped (see `video::testing::helper_program`).
    fn with_videos(&mut self) -> bool {
        self.video = video::testing::helper().map(Arc::new);
        self.video.is_some()
    }

    /// How long the index says a video lasts.
    fn length_ms(&self, name: &str) -> Option<i64> {
        self.library
            .index
            .read(|connection| {
                connection.query_row(
                    "SELECT duration_ms FROM items WHERE name = ?1",
                    [name],
                    |row| row.get(0),
                )
            })
            .unwrap()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join("Photos").join(name)
    }

    fn thumbnailer(&self, workers: usize, background: bool) -> Arc<Thumbnailer> {
        let events = self.events.clone();
        Thumbnailer::open(
            self.library.clone(),
            &self.folder.path().join("thumbs.db"),
            Arc::new(move |event| events.lock().unwrap().push(event)),
            ThumbnailerOptions {
                workers,
                tile_workers: 0,
                background,
                video: self.video.clone(),
                disk: self.disk.clone(),
                replan_after: Duration::ZERO,
                recheck_after: Duration::ZERO,
                picture_limits: self.picture_limits,
                pace: None,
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

    /// What the window has been told about tiles since the last call.
    fn told(&self) -> Vec<ThumbInfo> {
        std::mem::take(&mut *self.events.lock().unwrap())
            .into_iter()
            .filter_map(|event| match event {
                ThumbEvent::Changed(tiles) => Some(tiles),
                ThumbEvent::Progress(_) => None,
            })
            .flatten()
            .collect()
    }

    /// What the window has been told, once that is about at least `count`
    /// tiles. A tile's state changes a moment before the window hears of
    /// it, so a test that has just seen the state may be ahead of the news.
    fn told_about(&self, count: usize) -> Vec<ThumbInfo> {
        let started = Instant::now();
        let mut told = self.told();
        while told.len() < count && started.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(5));
            told.extend(self.told());
        }
        told
    }

    fn last_progress(&self) -> Option<Progress> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|event| match event {
                ThumbEvent::Progress(progress) => Some(*progress),
                ThumbEvent::Changed(_) => None,
            })
    }
}

/// Each tile's state, in item number order.
fn states(tiles: &[ThumbInfo]) -> Vec<(u32, ThumbState)> {
    let mut states: Vec<_> = tiles.iter().map(|tile| (tile.id, tile.state)).collect();
    states.sort_by_key(|(id, _)| *id);
    states
}

fn in_order<const N: usize>(states: [(u32, ThumbState); N]) -> Vec<(u32, ThumbState)> {
    let mut states = states.to_vec();
    states.sort_by_key(|(id, _)| *id);
    states
}

fn size_of(jpeg: &[u8]) -> (u32, u32) {
    let picture = image::load_from_memory(jpeg).unwrap();
    (picture.width(), picture.height())
}

#[test]
fn tiles_on_screen_get_thumbnails_and_the_window_is_told() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(800, 600, [200, 30, 30])),
        ("b.jpg", picture(600, 800, [30, 200, 30])),
    ]);
    let (a, b) = (fixture.id("a.jpg"), fixture.id("b.jpg"));
    let thumbnailer = fixture.thumbnailer(2, false);

    let answer = thumbnailer.request(&[a], &[b], None).unwrap();
    assert_eq!(
        states(&answer),
        in_order([(a, ThumbState::Pending), (b, ThumbState::Pending)])
    );
    assert!(answer.iter().all(|tile| tile.version == 0));

    thumbnailer.wait_until_idle();
    let told = fixture.told();
    assert_eq!(
        states(&told),
        in_order([(a, ThumbState::Ready), (b, ThumbState::Ready)])
    );
    assert!(told.iter().all(|tile| tile.version > 0));
    assert_eq!(
        size_of(&thumbnailer.picture(a).unwrap().unwrap()),
        (320, 240)
    );
    assert_eq!(
        size_of(&thumbnailer.picture(b).unwrap().unwrap()),
        (240, 320)
    );

    // Asked again, the answer is immediate and nothing more is announced.
    let again = thumbnailer.request(&[a, b], &[], None).unwrap();
    assert_eq!(
        states(&again),
        in_order([(a, ThumbState::Ready), (b, ThumbState::Ready)])
    );
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.told(), []);
    thumbnailer.shutdown();
}

/// An answer and the news of a finished thumbnail reach the window by
/// different routes, so the window may get them in either order. The
/// numbers on them say which is the newer.
/// Asks about `ids` as tiles on screen until none is still waiting, and
/// gives up after ten seconds.
fn states_once_settled(thumbnailer: &Thumbnailer, ids: &[u32]) -> Vec<(u32, ThumbState)> {
    let started = Instant::now();
    loop {
        let answer = thumbnailer.request(ids, &[], None).unwrap();
        if answer.iter().all(|tile| tile.state != ThumbState::Pending)
            || started.elapsed() > Duration::from_secs(10)
        {
            return states(&answer);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn tiles_on_screen_do_not_wait_for_the_caches_disk() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("b.jpg", picture(300, 400, [30, 200, 30])),
    ]);
    let (a, b) = (fixture.id("a.jpg"), fixture.id("b.jpg"));
    let thumbnailer = fixture.thumbnailer(1, false);

    // The disk the cache is on has stopped answering, as a busy or slow
    // one does for seconds at a time.
    let held = thumbnailer.cache.hold_writes();

    // Asked for once. The window then hears of both, with the disk still
    // not answering. (Asking again meanwhile could carry the news in the
    // answer instead, and the window is told a thing once.)
    let answer = thumbnailer.request(&[a, b], &[], None).unwrap();
    assert_eq!(
        states(&answer),
        in_order([(a, ThumbState::Pending), (b, ThumbState::Pending)])
    );
    assert_eq!(
        states(&fixture.told_about(2)),
        in_order([(a, ThumbState::Ready), (b, ThumbState::Ready)])
    );
    assert_eq!(thumbnailer.cache.written(), 0);
    let jpeg = thumbnailer.picture(a).unwrap().expect("a thumbnail");
    assert_eq!(size_of(&jpeg), (320, 240));

    // Once the disk answers they are written, and are there the next time.
    drop(held);
    thumbnailer.wait_until_idle();
    assert_eq!(thumbnailer.cache.written(), 2);
    thumbnailer.shutdown();
    drop(thumbnailer);

    let again = fixture.thumbnailer(1, false);
    assert_eq!(again.picture(a).unwrap(), Some(jpeg));
    again.shutdown();
}

#[test]
fn the_background_holds_off_while_the_caches_disk_is_behind_and_tiles_carry_on() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("b.jpg", picture(400, 300, [30, 200, 30])),
        ("c.jpg", picture(400, 300, [30, 30, 200])),
        ("d.jpg", picture(400, 300, [200, 200, 30])),
    ]);
    let thumbnailer = fixture.thumbnailer(1, true);
    // One unwritten thumbnail already counts as behind.
    thumbnailer.cache.set_room(1, usize::MAX);
    let held = thumbnailer.cache.hold_writes();

    // The background makes one, and then waits for the disk.
    let started = Instant::now();
    while thumbnailer.progress().done < 1 && started.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(150));
    assert_eq!(thumbnailer.progress(), Progress { done: 1, total: 4 });

    // A tile on screen is still made at once.
    let d = fixture.id("d.jpg");
    let on_screen = if thumbnailer.picture(d).unwrap().is_some() {
        fixture.id("a.jpg")
    } else {
        d
    };
    assert_eq!(
        states_once_settled(&thumbnailer, &[on_screen]),
        [(on_screen, ThumbState::Ready)]
    );
    assert!(thumbnailer.picture(on_screen).unwrap().is_some());
    thread::sleep(Duration::from_millis(100));
    assert_eq!(thumbnailer.progress(), Progress { done: 2, total: 4 });

    // The disk catches up, and so does the background.
    drop(held);
    thumbnailer.wait_until_idle();
    assert_eq!(thumbnailer.progress(), Progress { done: 4, total: 4 });
    assert_eq!(thumbnailer.cache.written(), 4);
    thumbnailer.shutdown();
}

#[test]
fn answers_and_news_are_numbered_in_the_order_they_were_made() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(800, 600, [200, 30, 30])),
        ("broken.jpg", b"this is not a picture".to_vec()),
    ]);
    let (a, broken) = (fixture.id("a.jpg"), fixture.id("broken.jpg"));
    let thumbnailer = fixture.thumbnailer(2, false);

    let answer = thumbnailer.request(&[a, broken], &[], None).unwrap();
    assert!(answer.iter().all(|tile| tile.state == ThumbState::Pending));
    let answered = answer[0].seq;
    assert!(answer.iter().all(|tile| tile.seq == answered));

    // The news that follows is newer than the answer, whichever of the two
    // the window receives first.
    thumbnailer.wait_until_idle();
    let told = fixture.told();
    assert_eq!(
        states(&told),
        in_order([(a, ThumbState::Ready), (broken, ThumbState::Failed)])
    );
    assert!(told.iter().all(|tile| tile.seq > answered));
    assert_ne!(told[0].seq, told[1].seq);

    // And a later answer is newer than that news.
    let again = thumbnailer.request(&[a, broken], &[], None).unwrap();
    let newest_news = told.iter().map(|tile| tile.seq).max().unwrap();
    assert!(again.iter().all(|tile| tile.seq > newest_news));
    thumbnailer.shutdown();
}

#[test]
fn thumbnails_are_kept_between_runs_and_not_made_twice() {
    let fixture = Fixture::new(&[("a.jpg", picture(800, 600, [200, 30, 30]))]);
    let a = fixture.id("a.jpg");
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();
    let first = thumbnailer.request(&[a], &[], None).unwrap();
    thumbnailer.shutdown();
    drop(thumbnailer);
    assert_eq!(fixture.disk.opened(), ["a.jpg"]);

    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();
    let second = thumbnailer.request(&[a], &[], None).unwrap();

    assert_eq!(second, first);
    assert_eq!(second[0].state, ThumbState::Ready);
    assert_eq!(
        fixture.disk.opened(),
        ["a.jpg"],
        "the file was opened again"
    );
    assert_eq!(thumbnailer.progress(), Progress { done: 1, total: 1 });
    thumbnailer.shutdown();
}

#[test]
fn the_whole_library_is_done_in_the_background() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("2019/b.jpg", picture(400, 300, [30, 200, 30])),
        ("2019/Lisbon/c.JPG", picture(400, 300, [30, 30, 200])),
        ("2019/clip.mp4", b"not looked at".to_vec()),
        // An iPhone photo, which is for the helper program; there is
        // none here.
        ("2019/phone.heic", b"not looked at".to_vec()),
    ]);
    let thumbnailer = fixture.thumbnailer(3, true);

    thumbnailer.wait_until_idle();

    for name in ["a.jpg", "b.jpg", "c.JPG"] {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_some(),
            "{name}"
        );
    }
    for name in ["clip.mp4", "phone.heic"] {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_none(),
            "{name}"
        );
    }
    let mut opened = fixture.disk.opened();
    opened.sort();
    assert_eq!(opened, ["a.jpg", "b.jpg", "c.JPG"]);
    assert_eq!(thumbnailer.progress(), Progress { done: 3, total: 3 });
    assert_eq!(
        fixture.last_progress(),
        Some(Progress { done: 3, total: 3 })
    );
    thumbnailer.shutdown();
}

#[test]
fn a_file_that_is_not_a_picture_is_remembered_and_not_tried_again() {
    let fixture = Fixture::new(&[("broken.jpg", b"this is not a picture".to_vec())]);
    let broken = fixture.id("broken.jpg");
    let thumbnailer = fixture.thumbnailer(1, false);

    thumbnailer.request(&[broken], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(broken, ThumbState::Failed)]);
    assert_eq!(thumbnailer.picture(broken).unwrap(), None);
    thumbnailer.shutdown();
    drop(thumbnailer);

    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    let answer = thumbnailer.request(&[broken], &[], None).unwrap();
    assert_eq!(states(&answer), [(broken, ThumbState::Failed)]);
    assert_eq!(fixture.disk.opened(), ["broken.jpg"], "it was tried again");
    thumbnailer.shutdown();
}

/// A picture that cannot be read a little at a time: 2,000 by 1,500
/// pixels, 9 MB once open.
fn bmp_of_nine_megabytes() -> Vec<u8> {
    let mut bytes = io::Cursor::new(Vec::new());
    RgbImage::from_pixel(2000, 1500, Rgb([30, 30, 200]))
        .write_to(&mut bytes, ImageFormat::Bmp)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn a_picture_too_large_for_this_computer_says_so_and_is_tried_again_on_a_larger_one() {
    let mut fixture = Fixture::new(&[("huge.bmp", bmp_of_nine_megabytes())]);
    let huge = fixture.id("huge.bmp");
    // A computer where one picture may take 1 MB.
    fixture.picture_limits = Some((1 << 20, 1 << 20));
    let thumbnailer = fixture.thumbnailer(1, false);

    thumbnailer.request(&[huge], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(huge, ThumbState::TooLarge)]);
    assert_eq!(thumbnailer.picture(huge).unwrap(), None);
    thumbnailer.shutdown();
    drop(thumbnailer);

    // It is remembered: started again, the same computer does not open
    // the file a second time.
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    let answer = thumbnailer.request(&[huge], &[], None).unwrap();
    assert_eq!(states(&answer), [(huge, ThumbState::TooLarge)]);
    assert_eq!(fixture.disk.opened(), ["huge.bmp"], "it was tried again");
    thumbnailer.shutdown();
    drop(thumbnailer);

    // With the same cache on a computer that has the memory, the tile
    // asks again and gets its thumbnail.
    fixture.picture_limits = Some((1 << 20, 64 << 20));
    let thumbnailer = fixture.thumbnailer(1, false);
    let answer = thumbnailer.request(&[huge], &[], None).unwrap();
    assert_eq!(states(&answer), [(huge, ThumbState::Pending)]);
    assert_eq!(states(&fixture.told_about(1)), [(huge, ThumbState::Ready)]);
    let jpeg = thumbnailer.picture(huge).unwrap().expect("a thumbnail");
    assert_eq!(size_of(&jpeg), (320, 240));
    thumbnailer.shutdown();
}

#[test]
fn a_giant_png_gets_its_thumbnail_without_being_opened_whole() {
    let mut png = io::Cursor::new(Vec::new());
    RgbImage::from_pixel(2000, 1500, Rgb([30, 200, 30]))
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    let mut fixture = Fixture::new(&[("scan.png", png.into_inner())]);
    let scan = fixture.id("scan.png");
    // 9 MB whole, on a computer where one picture may take 1 MB.
    fixture.picture_limits = Some((1 << 20, 1 << 20));
    let thumbnailer = fixture.thumbnailer(1, false);

    thumbnailer.request(&[scan], &[], None).unwrap();

    assert_eq!(states(&fixture.told_about(1)), [(scan, ThumbState::Ready)]);
    let jpeg = thumbnailer.picture(scan).unwrap().expect("a thumbnail");
    assert_eq!(size_of(&jpeg), (320, 240));
    thumbnailer.shutdown();
}

#[test]
fn a_moving_picture_is_told_apart_and_made_into_a_film_to_be_played() {
    let moving = animation::testing::gif_of(120, 90, 4);
    let fixture = Fixture::new(&[
        ("moving.gif", moving.clone()),
        ("still.gif", animation::testing::gif_of(120, 90, 1)),
        (
            "moving.png",
            animation::testing::png_saying_it_is_animated(6),
        ),
        ("photo.jpg", picture(400, 300, [200, 30, 30])),
    ]);
    let ids = ["moving.gif", "still.gif", "moving.png", "photo.jpg"].map(|name| fixture.id(name));
    let [gif, still, png, photo] = ids;
    let thumbnailer = fixture.thumbnailer(2, false);

    thumbnailer.request(&ids, &[], None).unwrap();
    let told = fixture.told_about(4);
    assert!(told.iter().all(|tile| tile.state == ThumbState::Ready));
    let animated = |told: &[ThumbInfo]| -> Vec<u32> {
        let mut ids: Vec<u32> = told
            .iter()
            .filter(|tile| tile.animated)
            .map(|tile| tile.id)
            .collect();
        ids.sort_unstable();
        ids
    };
    let mut moving_ids = vec![gif, png];
    moving_ids.sort_unstable();
    assert_eq!(animated(&told), moving_ids);

    // Asked again, the answer comes from the cache and says the same.
    let answer = thumbnailer.request(&ids, &[], None).unwrap();
    assert_eq!(animated(&answer), moving_ids);

    // Every one of them has a still thumbnail as before.
    for id in ids {
        let jpeg = thumbnailer.picture(id).unwrap().expect("a thumbnail");
        assert_eq!(&jpeg[..2], [0xFF, 0xD8]);
    }
    // The moving ones can be had as films: their pictures side by side.
    let film = thumbnailer.film(gif).unwrap().expect("a film");
    assert_eq!(film.delays_ms, [100, 100, 100, 100]);
    assert_eq!((film.width, film.height), (120, 90));
    assert_eq!((film.columns, film.rows), (2, 2));
    // Each has its own edge repeated around it, so the film is larger
    // than the pictures alone.
    let opened = image::load_from_memory(&film.jpeg).unwrap();
    let room = |side: u32| 2 * (side + 2 * film.margin);
    assert_eq!((opened.width(), opened.height()), (room(120), room(90)));
    assert!(thumbnailer.film(png).unwrap().is_none(), "its note lies");
    // The others have none.
    assert_eq!(thumbnailer.film(still).unwrap(), None);
    assert_eq!(thumbnailer.film(photo).unwrap(), None);
    assert_eq!(thumbnailer.film(9_999).unwrap(), None);
    thumbnailer.shutdown();
}

#[test]
fn a_film_is_made_once_and_made_again_when_the_file_changes() {
    let fixture = Fixture::new(&[("moving.gif", animation::testing::gif_of(120, 90, 4))]);
    let gif = fixture.id("moving.gif");
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer.request(&[gif], &[], None).unwrap();
    fixture.told_about(1);
    assert_eq!(fixture.disk.opened(), ["moving.gif"]);

    let first = thumbnailer.film(gif).unwrap().expect("a film");
    let again = thumbnailer.film(gif).unwrap().expect("a film");
    assert!(Arc::ptr_eq(&first, &again));
    // Once for the thumbnail, once for the film.
    assert_eq!(fixture.disk.opened().len(), 2);

    // The file is replaced by a longer one. Until its thumbnail has been
    // made again there is no film; then there is a new one.
    let replacement = animation::testing::gif_of(100, 100, 6);
    let new_size = replacement.len() as i64;
    fs::write(fixture.path("moving.gif"), replacement).unwrap();
    fixture
        .library
        .index
        .write(move |transaction| {
            transaction.execute(
                "UPDATE items SET size = ?1, modified_ns = modified_ns + 1 WHERE id = ?2",
                rusqlite::params![new_size, gif],
            )
        })
        .unwrap();
    assert_eq!(thumbnailer.film(gif).unwrap(), None);
    thumbnailer.request(&[gif], &[], None).unwrap();
    assert!(fixture.told_about(1)[0].animated);
    let new = thumbnailer.film(gif).unwrap().expect("a film");
    assert_eq!(new.delays_ms.len(), 6);
    thumbnailer.shutdown();
}

#[test]
fn no_film_is_made_for_a_tile_that_has_scrolled_away() {
    let fixture = Fixture::new(&[
        ("a.gif", animation::testing::gif_of(120, 90, 4)),
        ("b.gif", animation::testing::gif_of(120, 90, 4)),
    ]);
    let (a, b) = (fixture.id("a.gif"), fixture.id("b.gif"));
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer.request(&[a, b], &[], None).unwrap();
    fixture.told_about(2);
    let opened = fixture.disk.opened().len();

    // Tile a asked, and by the time its turn came only b was playing.
    assert_eq!(thumbnailer.film_for_tile(a, &[b]).unwrap(), None);
    assert_eq!(fixture.disk.opened().len(), opened, "the file was opened");

    // Tile b is playing: its film is made.
    assert!(thumbnailer.film_for_tile(b, &[b]).unwrap().is_some());
    assert_eq!(fixture.disk.opened().len(), opened + 1);
    // A film that is already made is handed over whoever asks.
    assert!(thumbnailer.film_for_tile(b, &[]).unwrap().is_some());
    assert_eq!(fixture.disk.opened().len(), opened + 1);
    // The window loading a film is not held to the list.
    assert!(thumbnailer.film(a).unwrap().is_some());
    thumbnailer.shutdown();
}

#[test]
fn a_moving_picture_that_went_online_only_is_not_opened_to_be_played() {
    let fixture = Fixture::new(&[("moving.gif", animation::testing::gif_of(120, 90, 4))]);
    let gif = fixture.id("moving.gif");
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer.request(&[gif], &[], None).unwrap();
    assert!(fixture.told_about(1)[0].animated);
    assert_eq!(fixture.disk.opened(), ["moving.gif"]);

    // OneDrive or iCloud frees up space.
    fixture.disk.mark_cloud_only("moving.gif");

    assert_eq!(thumbnailer.film(gif).unwrap(), None);
    assert_eq!(fixture.disk.opened(), ["moving.gif"], "it was opened again");
    // Once the marks have been looked at, the tile is told to keep still.
    thumbnailer.request(&[gif], &[], None).unwrap();
    let told = fixture.told_about(1);
    assert_eq!(states(&told), [(gif, ThumbState::ReadyCloud)]);
    assert!(!told[0].animated);
    let answer = thumbnailer.request(&[gif], &[], None).unwrap();
    assert_eq!(states(&answer), [(gif, ThumbState::ReadyCloud)]);
    assert!(!answer[0].animated);
    assert_eq!(fixture.disk.opened(), ["moving.gif"], "it was opened again");
    thumbnailer.shutdown();
}

#[test]
fn thumbnails_from_before_moving_pictures_were_looked_for_are_made_again_once() {
    let fixture = Fixture::new(&[
        ("moving.gif", animation::testing::gif_of(120, 90, 4)),
        ("photo.jpg", picture(400, 300, [200, 30, 30])),
    ]);
    let (gif, photo) = (fixture.id("moving.gif"), fixture.id("photo.jpg"));
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    let before = thumbnailer.request(&[gif, photo], &[], None).unwrap();
    thumbnailer.shutdown();
    drop(thumbnailer);
    // The cache as an earlier version left it: nothing said about moving
    // pictures, and no note that they have been looked for.
    let cache = rusqlite::Connection::open(fixture.folder.path().join("thumbs.db")).unwrap();
    cache
        .execute_batch(
            "UPDATE thumbs SET animated = 0;
             DELETE FROM about WHERE key = 'animations_looked_for';",
        )
        .unwrap();
    drop(cache);

    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    let after = thumbnailer.request(&[gif, photo], &[], None).unwrap();
    let of = |tiles: &[ThumbInfo], id: u32| *tiles.iter().find(|tile| tile.id == id).unwrap();
    assert!(of(&after, gif).animated);
    // The photo's thumbnail is the one it had.
    assert_eq!(of(&after, photo).version, of(&before, photo).version);
    // Of the two files opened the first time, only the GIF was opened again.
    let mut opened = fixture.disk.opened();
    assert_eq!(opened.pop().as_deref(), Some("moving.gif"));
    opened.sort();
    assert_eq!(opened, ["moving.gif", "photo.jpg"]);
    thumbnailer.shutdown();
    drop(thumbnailer);

    // And only once: started again, nothing is opened.
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.disk.opened().len(), 3);
    thumbnailer.shutdown();
}

#[test]
fn a_toast_preview_does_not_open_an_online_only_file() {
    let fixture = Fixture::new(&[("online.jpg", picture(40, 30, [10, 20, 30]))]);
    fixture.disk.mark_cloud_only("online.jpg");
    let id = fixture.id("online.jpg");
    let thumbnailer = fixture.thumbnailer(1, false);
    let info = thumbnailer.preview(id).unwrap();
    assert_eq!(info.state, ThumbState::Cloud);
    thumbnailer.wait_until_idle();
    assert!(
        fixture.disk.opened().is_empty(),
        "the toast must not open an online-only file"
    );
    assert_eq!(thumbnailer.preview(id).unwrap().state, ThumbState::Cloud);
    thumbnailer.shutdown();
}

#[test]
fn a_toast_preview_makes_a_thumbnail_of_a_photo_on_this_computer() {
    let fixture = Fixture::new(&[("here.jpg", picture(40, 30, [1, 2, 3]))]);
    let id = fixture.id("here.jpg");
    let thumbnailer = fixture.thumbnailer(1, false);
    assert_eq!(thumbnailer.preview(id).unwrap().state, ThumbState::Pending);
    thumbnailer.wait_until_idle();
    let ready = thumbnailer.preview(id).unwrap();
    assert_eq!(ready.state, ThumbState::Ready);
    assert_eq!(fixture.disk.opened(), ["here.jpg"]);
    // Asking again uses the cache. The file is not opened a second time.
    assert_eq!(thumbnailer.preview(id).unwrap().state, ThumbState::Ready);
    assert_eq!(fixture.disk.opened(), ["here.jpg"]);
    thumbnailer.shutdown();
}

#[test]
fn a_cloud_only_file_is_never_opened_and_gets_its_thumbnail_once_downloaded() {
    let fixture = Fixture::new(&[
        ("here.jpg", picture(400, 300, [200, 30, 30])),
        ("online.jpg", picture(400, 300, [30, 200, 30])),
    ]);
    fixture.disk.mark_cloud_only("online.jpg");
    let (here, online) = (fixture.id("here.jpg"), fixture.id("online.jpg"));
    // The background pass meets the file too.
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();

    let answer = thumbnailer.request(&[here, online], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(
        states(&answer),
        in_order([(here, ThumbState::Ready), (online, ThumbState::Cloud)])
    );
    assert_eq!(thumbnailer.picture(online).unwrap(), None);
    assert_eq!(fixture.disk.opened(), ["here.jpg"]);
    // Nothing is left waiting, so the status bar's count can finish.
    assert_eq!(thumbnailer.progress(), Progress { done: 2, total: 2 });

    // Looking again while it is still online changes nothing.
    fixture.told();
    thumbnailer.request(&[here, online], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.told(), []);
    assert_eq!(fixture.disk.opened(), ["here.jpg"]);

    // The user (not Lightfolder) brings the file onto this computer.
    fixture.disk.download("online.jpg");
    let answer = thumbnailer.request(&[here, online], &[], None).unwrap();
    assert!(
        answer
            .iter()
            .any(|tile| tile.id == online && tile.state == ThumbState::Cloud)
    );
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(online, ThumbState::Ready)]);
    assert!(thumbnailer.picture(online).unwrap().is_some());
    thumbnailer.shutdown();
}

#[test]
fn a_photo_that_goes_online_only_keeps_its_thumbnail_and_is_marked_without_being_opened() {
    let fixture = Fixture::new(&[
        ("stays.jpg", picture(400, 300, [200, 30, 30])),
        ("leaves.jpg", picture(400, 300, [30, 200, 30])),
    ]);
    let (stays, leaves) = (fixture.id("stays.jpg"), fixture.id("leaves.jpg"));
    let thumbnailer = fixture.thumbnailer(2, false);
    thumbnailer.request(&[stays, leaves], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    let jpeg = thumbnailer.picture(leaves).unwrap().expect("a thumbnail");
    let mut opened = fixture.disk.opened();
    opened.sort();
    assert_eq!(opened, ["leaves.jpg", "stays.jpg"]);
    fixture.told();

    // OneDrive or iCloud frees up space: the photo's contents leave this
    // computer. The thumbnail made earlier is still shown, at once.
    fixture.disk.mark_cloud_only("leaves.jpg");
    let answer = thumbnailer.request(&[stays, leaves], &[], None).unwrap();
    assert_eq!(
        states(&answer),
        in_order([(stays, ThumbState::Ready), (leaves, ThumbState::Ready)])
    );
    // A moment later the window hears that it is online only now. That
    // was learned from the file's marks: nothing was opened again.
    thumbnailer.wait_until_idle();
    let told = fixture.told();
    assert_eq!(states(&told), [(leaves, ThumbState::ReadyCloud)]);
    // The same thumbnail as before, so the window does not load it again.
    let before = answer.iter().find(|tile| tile.id == leaves).unwrap();
    assert_eq!(told[0].version, before.version);
    assert_eq!(thumbnailer.picture(leaves).unwrap(), Some(jpeg.clone()));
    assert_eq!(fixture.disk.opened().len(), 2);

    // The next answer says so straight away, and there is no more news.
    let answer = thumbnailer.request(&[stays, leaves], &[], None).unwrap();
    assert_eq!(
        states(&answer),
        in_order([(stays, ThumbState::Ready), (leaves, ThumbState::ReadyCloud)])
    );
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.told(), []);

    // Tiles that are only near the screen are not looked at.
    fixture.disk.mark_cloud_only("stays.jpg");
    thumbnailer.request(&[], &[stays], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.told(), []);

    // The user (not Lightfolder) brings the photo back: the mark goes, and
    // the thumbnail is not made again.
    fixture.disk.download("leaves.jpg");
    fixture.disk.download("stays.jpg");
    thumbnailer.request(&[stays, leaves], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(leaves, ThumbState::Ready)]);
    assert_eq!(thumbnailer.picture(leaves).unwrap(), Some(jpeg));
    assert_eq!(fixture.disk.opened().len(), 2);
    thumbnailer.shutdown();
}

#[test]
fn a_cloud_only_file_seen_first_on_screen_is_announced_as_cloud() {
    let fixture = Fixture::new(&[
        ("online.jpg", picture(400, 300, [30, 200, 30])),
        ("online.mp4", b"not looked at".to_vec()),
        ("here.mp4", b"not looked at".to_vec()),
    ]);
    fixture.disk.mark_cloud_only("online.jpg");
    fixture.disk.mark_cloud_only("online.mp4");
    let ids = [
        fixture.id("online.jpg"),
        fixture.id("online.mp4"),
        fixture.id("here.mp4"),
    ];
    let thumbnailer = fixture.thumbnailer(2, false);

    let answer = thumbnailer.request(&ids, &[], None).unwrap();
    assert_eq!(
        states(&answer),
        in_order([
            (ids[0], ThumbState::Pending),
            (ids[1], ThumbState::Unsupported),
            (ids[2], ThumbState::Unsupported)
        ])
    );
    thumbnailer.wait_until_idle();

    // The video that is on this computer has nothing new to show.
    assert_eq!(
        states(&fixture.told()),
        in_order([(ids[0], ThumbState::Cloud), (ids[1], ThumbState::Cloud)])
    );
    assert_eq!(fixture.disk.opened(), [] as [&str; 0]);
    thumbnailer.shutdown();
}

#[test]
fn a_changed_file_gets_a_new_thumbnail() {
    let fixture = Fixture::new(&[("a.jpg", picture(800, 600, [200, 30, 30]))]);
    let a = fixture.id("a.jpg");
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer.request(&[a], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    let before = fixture.told()[0];

    // The file is replaced by a portrait picture, and the index hears of it.
    let replacement = picture(600, 800, [30, 30, 200]);
    let new_size = replacement.len() as i64;
    fs::write(fixture.path("a.jpg"), replacement).unwrap();
    fixture
        .library
        .index
        .write(move |transaction| {
            transaction.execute(
                "UPDATE items SET size = ?1, modified_ns = modified_ns + 1 WHERE id = ?2",
                rusqlite::params![new_size, a],
            )
        })
        .unwrap();
    thread::sleep(Duration::from_millis(2));

    let answer = thumbnailer.request(&[a], &[], None).unwrap();
    assert_eq!(answer[0].state, ThumbState::Pending);
    thumbnailer.wait_until_idle();
    let after = fixture.told()[0];
    assert_eq!(after.state, ThumbState::Ready);
    assert_ne!(after.version, before.version);
    assert_eq!(
        size_of(&thumbnailer.picture(a).unwrap().unwrap()),
        (240, 320)
    );
    thumbnailer.shutdown();
}

#[test]
fn a_file_that_cannot_be_read_is_tried_again_after_the_library_changes() {
    let fixture = Fixture::new(&[("a.jpg", picture(400, 300, [200, 30, 30]))]);
    let a = fixture.id("a.jpg");
    let contents = fs::read(fixture.path("a.jpg")).unwrap();
    let modified = fs::metadata(fixture.path("a.jpg"))
        .unwrap()
        .modified()
        .unwrap();
    // Adding the folder also watches it. About a second after a file is
    // deleted, that watch takes the file out of the index, and a thumbnail
    // is not reported for an item that has gone. This test wants the row
    // kept and the file missing, so watching is stopped first, and that is
    // waited for.
    let library_folder = fixture.library.snapshot().unwrap().library_folders[0].id;
    fixture.library.set_watch(library_folder, false).unwrap();
    fs::remove_file(fixture.path("a.jpg")).unwrap();
    let thumbnailer = fixture.thumbnailer(1, false);

    thumbnailer.request(&[a], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(a, ThumbState::Failed)]);
    // Not tried over and over while nothing has changed.
    let answer = thumbnailer.request(&[a], &[], None).unwrap();
    assert_eq!(answer[0].state, ThumbState::Failed);
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.disk.opened().len(), 1);

    // The drive comes back.
    fs::write(fixture.path("a.jpg"), contents).unwrap();
    File::options()
        .write(true)
        .open(fixture.path("a.jpg"))
        .unwrap()
        .set_modified(modified)
        .unwrap();
    thumbnailer.library_changed();
    let answer = thumbnailer.request(&[a], &[], None).unwrap();
    assert_eq!(answer[0].state, ThumbState::Pending);
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(a, ThumbState::Ready)]);
    thumbnailer.shutdown();
}

#[test]
fn tiles_that_scrolled_away_are_dropped() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("b.jpg", picture(400, 300, [200, 30, 30])),
        ("c.jpg", picture(400, 300, [200, 30, 30])),
        ("d.jpg", picture(400, 300, [200, 30, 30])),
    ]);
    let ids: Vec<u32> = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"]
        .iter()
        .map(|name| fixture.id(name))
        .collect();
    let thumbnailer = fixture.thumbnailer(1, false);

    // The one worker starts on the first tile and is held there.
    fixture.disk.hold();
    thumbnailer.request(&ids[..3], &[], None).unwrap();
    while fixture.disk.opened().is_empty() {
        thread::sleep(Duration::from_millis(1));
    }
    // The window scrolls: only the last tile is on screen now.
    thumbnailer.request(&ids[3..], &[], None).unwrap();
    fixture.disk.release();
    thumbnailer.wait_until_idle();

    assert_eq!(fixture.disk.opened(), ["a.jpg", "d.jpg"]);
    // Only the tile now on screen is announced.
    assert_eq!(states(&fixture.told()), [(ids[3], ThumbState::Ready)]);
    thumbnailer.shutdown();
}

#[test]
fn tiles_on_screen_go_first_then_nearby_then_the_open_folder_then_newest_folders() {
    let mut files = Vec::new();
    for folder in ["old", "middle", "new"] {
        for number in 1..=3 {
            files.push((
                format!("{folder}/{folder}{number}.jpg"),
                picture(40, 30, [200, 30, 30]),
            ));
        }
    }
    let files: Vec<(&str, Vec<u8>)> = files
        .iter()
        .map(|(name, contents)| (name.as_str(), contents.clone()))
        .collect();
    let folder = tempfile::tempdir().unwrap();
    let photos = folder.path().join("Photos");
    for (name, contents) in &files {
        let path = photos.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        let year = match name.split('/').next().unwrap() {
            "old" => 2001,
            "middle" => 2010,
            _ => 2020,
        };
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs((year - 1970) * 31_557_600))
            .unwrap();
    }
    let library = Library::open(&folder.path().join("index.db"), Arc::new(|| {})).unwrap();
    library.add_folder(&photos).unwrap();
    library.wait_for_scans();
    let fixture = Fixture {
        folder,
        library,
        disk: Arc::new(TestDisk::default()),
        video: None,
        picture_limits: None,
        events: Arc::new(Mutex::new(Vec::new())),
    };

    // The one worker starts on the newest folder and is held there.
    fixture.disk.hold();
    let thumbnailer = fixture.thumbnailer(1, true);
    while fixture.disk.opened().is_empty() {
        thread::sleep(Duration::from_millis(1));
    }
    // The window opens the old folder, showing its third photo, with its
    // second just off screen.
    thumbnailer
        .request(
            &[fixture.id("old3.jpg")],
            &[fixture.id("old2.jpg")],
            Some(fixture.folder_id("old")),
        )
        .unwrap();
    fixture.disk.release();
    thumbnailer.wait_until_idle();

    let opened = fixture.disk.opened();
    let kinds: Vec<String> = opened
        .iter()
        .map(|name| {
            name.chars()
                .filter(|c| c.is_ascii_alphabetic())
                .collect::<String>()
        })
        .map(|name| name.trim_end_matches("jpg").to_owned())
        .collect();
    assert_eq!(
        kinds,
        [
            "new", // already under way
            "old", "old", "old", // the open folder
            "new", "new", // then the newest folder
            "middle", "middle", "middle",
        ]
    );
    // Within the open folder: the tile on screen, the one just off screen,
    // then the rest.
    assert_eq!(opened[1..4], ["old3.jpg", "old2.jpg", "old1.jpg"]);
    thumbnailer.shutdown();
}

#[test]
fn removing_a_folder_drops_its_thumbnails() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("b.jpg", picture(400, 300, [200, 30, 30])),
    ]);
    let a = fixture.id("a.jpg");
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();
    assert!(thumbnailer.picture(a).unwrap().is_some());

    let library_folder = fixture.library.snapshot().unwrap().library_folders[0].id;
    fixture.library.remove_folder(library_folder).unwrap();
    thumbnailer.library_changed();
    thumbnailer.wait_until_idle();

    assert_eq!(thumbnailer.picture(a).unwrap(), None);
    assert!(thumbnailer.cache.everything().unwrap().is_empty());
    assert_eq!(thumbnailer.progress(), Progress { done: 0, total: 0 });
    // A tile for an item that is gone is left out of the answer.
    assert_eq!(thumbnailer.request(&[a], &[], None).unwrap(), []);
    thumbnailer.shutdown();
}

#[test]
fn photos_found_later_join_the_background_work() {
    let fixture = Fixture::new(&[("a.jpg", picture(400, 300, [200, 30, 30]))]);
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();

    let more = fixture.folder.path().join("More");
    fs::create_dir_all(&more).unwrap();
    fs::write(more.join("z.jpg"), picture(400, 300, [30, 30, 200])).unwrap();
    fixture.library.add_folder(&more).unwrap();
    fixture.library.wait_for_scans();
    thumbnailer.library_changed();
    thumbnailer.wait_until_idle();

    assert!(thumbnailer.picture(fixture.id("z.jpg")).unwrap().is_some());
    assert_eq!(thumbnailer.progress(), Progress { done: 2, total: 2 });
    thumbnailer.shutdown();
}

fn clip_bytes(name: &str) -> Vec<u8> {
    fs::read(clip(name)).unwrap()
}

/// A stand-in for the program that opens videos, which notes each time it
/// is started and then does whatever `then` says (a line of shell).
#[cfg(unix)]
struct CountingHelper {
    folder: tempfile::TempDir,
}

#[cfg(unix)]
impl CountingHelper {
    fn new(then: &str) -> CountingHelper {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("helper");
        let log = folder.path().join("started");
        fs::write(
            &program,
            format!("#!/bin/sh\necho started >> '{}'\n{then}\n", log.display()),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        CountingHelper { folder }
    }

    /// One that hands the work on to the real helper.
    fn real() -> Option<CountingHelper> {
        let real = video::testing::helper_program()?;
        Some(CountingHelper::new(&format!(
            "exec '{}' \"$@\"",
            real.display()
        )))
    }

    fn helper(&self) -> Arc<VideoHelper> {
        Arc::new(VideoHelper::new(self.folder.path().join("helper")))
    }

    fn times_started(&self) -> usize {
        fs::read_to_string(self.folder.path().join("started"))
            .map(|log| log.lines().count())
            .unwrap_or(0)
    }
}

#[test]
fn videos_get_thumbnails_and_the_lengths_found_on_the_way_are_kept() {
    let mut fixture = Fixture::new(&[
        ("phone.mp4", clip_bytes("phone.mp4")),
        ("old-camera.avi", clip_bytes("old-camera.avi")),
        ("upright.mp4", clip_bytes("phone-upright.mp4")),
        ("a.jpg", picture(800, 600, [200, 30, 30])),
    ]);
    if !fixture.with_videos() {
        return;
    }
    let ids = ["phone.mp4", "old-camera.avi", "upright.mp4", "a.jpg"].map(|name| fixture.id(name));
    let [phone, old_camera, upright, photo] = ids;
    let thumbnailer = fixture.thumbnailer(2, false);

    let answer = thumbnailer.request(&ids, &[], None).unwrap();
    assert!(answer.iter().all(|tile| tile.state == ThumbState::Pending));
    thumbnailer.wait_until_idle();

    assert_eq!(
        states(&fixture.told()),
        in_order(ids.map(|id| (id, ThumbState::Ready)))
    );
    for id in [phone, old_camera, photo] {
        assert_eq!(
            size_of(&thumbnailer.picture(id).unwrap().unwrap()),
            (320, 240)
        );
    }
    assert_eq!(
        size_of(&thumbnailer.picture(upright).unwrap().unwrap()),
        (240, 320)
    );
    // Nothing had read the videos' details, so the index had no lengths.
    for name in ["phone.mp4", "old-camera.avi", "upright.mp4"] {
        let length_ms = fixture.length_ms(name).unwrap();
        assert!((9_500..=10_500).contains(&length_ms), "{name}: {length_ms}");
    }
    thumbnailer.shutdown();
}

#[test]
fn a_length_the_index_already_has_is_left_alone() {
    let mut fixture = Fixture::new(&[("phone.mp4", clip_bytes("phone.mp4"))]);
    if !fixture.with_videos() {
        return;
    }
    let phone = fixture.id("phone.mp4");
    fixture
        .library
        .index
        .write(move |transaction| {
            transaction.execute("UPDATE items SET duration_ms = 9000 WHERE id = ?1", [phone])?;
            Ok(())
        })
        .unwrap();
    let thumbnailer = fixture.thumbnailer(1, true);

    thumbnailer.wait_until_idle();

    assert!(thumbnailer.picture(phone).unwrap().is_some());
    assert_eq!(fixture.length_ms("phone.mp4"), Some(9000));
    thumbnailer.shutdown();
}

#[test]
fn the_whole_library_includes_its_videos() {
    let mut fixture = Fixture::new(&[
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("2019/b.jpg", picture(400, 300, [30, 200, 30])),
        ("2019/clip.mp4", clip_bytes("phone.mp4")),
        ("2019/Lisbon/tape.mts", clip_bytes("camcorder.mts")),
    ]);
    if !fixture.with_videos() {
        return;
    }
    let thumbnailer = fixture.thumbnailer(2, true);

    thumbnailer.wait_until_idle();

    for name in ["a.jpg", "b.jpg", "clip.mp4", "tape.mts"] {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_some(),
            "{name}"
        );
    }
    let mut opened = fixture.disk.opened();
    opened.sort();
    assert_eq!(opened, ["a.jpg", "b.jpg", "clip.mp4", "tape.mts"]);
    assert_eq!(thumbnailer.progress(), Progress { done: 4, total: 4 });
    assert_eq!(
        fixture.last_progress(),
        Some(Progress { done: 4, total: 4 })
    );
    thumbnailer.shutdown();
}

/// One of the still pictures kept with the tests.
fn still_bytes(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/stills")
        .join(name);
    std::fs::read(path).unwrap()
}

type NamedFile = (&'static str, Vec<u8>);

/// A library with one of each of the less common kinds of still picture:
/// those the helper opens, and those the core reads itself.
fn uncommon_stills() -> (Vec<NamedFile>, [&'static str; 3], [&'static str; 5]) {
    use crate::stills::raw::tests as raw_files;
    let files = vec![
        ("IMG_0001.HEIC", still_bytes("phone.heic")),
        ("2019/picture.avif", still_bytes("picture.avif")),
        ("2019/scan.jp2", still_bytes("other.jp2")),
        (
            "2019/IMG_0002.CR2",
            raw_files::ordinary(raw_files::Shape::ORDINARY),
        ),
        ("2019/phone.dng", raw_files::phone()),
        ("2019/DSCF0003.RAF", raw_files::fujifilm()),
        ("2019/Lisbon/poster.psd", still_bytes("layers.psd")),
        ("2019/Lisbon/new.jxl", still_bytes("bare.jxl")),
    ];
    (
        files,
        ["IMG_0001.HEIC", "picture.avif", "scan.jp2"],
        [
            "IMG_0002.CR2",
            "phone.dng",
            "DSCF0003.RAF",
            "poster.psd",
            "new.jxl",
        ],
    )
}

#[test]
fn the_whole_library_includes_iphone_photos_raw_files_and_the_rest() {
    let (files, helped, read_here) = uncommon_stills();
    let mut fixture = Fixture::new(&files);
    if !fixture.with_videos() {
        return;
    }
    let thumbnailer = fixture.thumbnailer(2, true);

    thumbnailer.wait_until_idle();

    for name in helped.iter().chain(&read_here) {
        let jpeg = thumbnailer.picture(fixture.id(name)).unwrap();
        let jpeg = jpeg.unwrap_or_else(|| panic!("{name} has no thumbnail"));
        assert_eq!(&jpeg[..2], [0xFF, 0xD8], "{name}");
    }
    assert_eq!(thumbnailer.progress(), Progress { done: 8, total: 8 });
    // What was made is kept: nothing is opened a second time.
    thumbnailer.shutdown();
    drop(thumbnailer);
    let opened_before = fixture.disk.opened().len();
    assert_eq!(opened_before, 8);
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.disk.opened().len(), opened_before);
    thumbnailer.shutdown();
}

#[test]
fn without_the_helper_its_kinds_of_picture_are_not_opened_and_the_rest_are_made() {
    let (files, helped, read_here) = uncommon_stills();
    let fixture = Fixture::new(&files);
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();

    for name in read_here {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_some(),
            "{name}"
        );
    }
    let ids = helped.map(|name| fixture.id(name));
    assert_eq!(
        states_once_settled(&thumbnailer, &ids),
        in_order(ids.map(|id| (id, ThumbState::Unsupported)))
    );
    let mut opened = fixture.disk.opened();
    opened.sort();
    let mut expected = read_here.to_vec();
    expected.sort();
    assert_eq!(opened, expected);
    assert_eq!(thumbnailer.progress(), Progress { done: 5, total: 5 });
    thumbnailer.shutdown();
}

#[test]
fn a_helper_that_cannot_be_started_leaves_iphone_photos_as_they_were() {
    let (files, helped, read_here) = uncommon_stills();
    let mut fixture = Fixture::new(&files);
    fixture.video = Some(Arc::new(VideoHelper::new(
        fixture.folder.path().join("no-such-program"),
    )));
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();

    let ids = helped.map(|name| fixture.id(name));
    assert_eq!(
        states_once_settled(&thumbnailer, &ids),
        in_order(ids.map(|id| (id, ThumbState::Unsupported)))
    );
    for name in read_here {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_some(),
            "{name}"
        );
    }
    thumbnailer.wait_until_idle();
    let progress = thumbnailer.progress();
    assert_eq!(progress.done, progress.total);
    thumbnailer.shutdown();
    drop(thumbnailer);

    // Nothing was remembered against them: with the helper back, each
    // gets its thumbnail.
    if !fixture.with_videos() {
        return;
    }
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    for name in helped {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_some(),
            "{name}"
        );
    }
    thumbnailer.shutdown();
}

#[test]
fn cloud_only_files_of_the_newer_kinds_are_never_opened_either() {
    let (files, helped, read_here) = uncommon_stills();
    let mut fixture = Fixture::new(&files);
    let with_helper = fixture.with_videos();
    let names: Vec<&str> = helped.iter().chain(&read_here).copied().collect();
    for name in &names {
        fixture.disk.mark_cloud_only(name);
    }
    let ids: Vec<u32> = names.iter().map(|name| fixture.id(name)).collect();

    // Asked for as tiles on screen, and as the whole library in the
    // background, twice over.
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.request(&ids, &[], None).unwrap();
    thumbnailer.wait_until_idle();
    thumbnailer.request(&ids, &[], None).unwrap();
    thumbnailer.wait_until_idle();

    // Every way to a file's contents goes through the disk, which hands
    // out nothing for a cloud-only file.
    assert_eq!(fixture.disk.opened(), [] as [&str; 0], "nothing was opened");
    let mut expected: Vec<_> = ids.iter().map(|id| (*id, ThumbState::Cloud)).collect();
    expected.sort_by_key(|(id, _)| *id);
    assert_eq!(states_once_settled(&thumbnailer, &ids), expected);
    for id in &ids {
        assert_eq!(thumbnailer.picture(*id).unwrap(), None);
    }
    thumbnailer.shutdown();
    drop(thumbnailer);

    // Once a file is on this computer, its thumbnail appears.
    for name in &names {
        fixture.disk.download(name);
    }
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();
    let made = if with_helper {
        &names[..]
    } else {
        &read_here[..]
    };
    for name in made {
        assert!(
            thumbnailer.picture(fixture.id(name)).unwrap().is_some(),
            "{name}"
        );
    }
    thumbnailer.shutdown();
}

// Starting the helper is what takes the time, most of all on Windows.
#[cfg(unix)]
#[test]
fn the_helper_is_started_once_for_a_video_whose_own_notes_give_its_length() {
    let Some(counting) = CountingHelper::real() else {
        return;
    };
    let mut fixture = Fixture::new(&[
        ("phone.mp4", clip_bytes("phone.mp4")),
        ("old-camera.avi", clip_bytes("old-camera.avi")),
    ]);
    fixture.video = Some(counting.helper());
    let phone = fixture.id("phone.mp4");
    let old_camera = fixture.id("old-camera.avi");
    let thumbnailer = fixture.thumbnailer(1, false);

    // Nothing has read the file's details yet: the index has no length.
    assert_eq!(fixture.length_ms("phone.mp4"), None);
    thumbnailer.request(&[phone], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(phone, ThumbState::Ready)]);
    assert_eq!(counting.times_started(), 1);
    let length_ms = fixture.length_ms("phone.mp4").unwrap();
    assert!((9_500..=10_500).contains(&length_ms), "{length_ms}");

    // An AVI's notes do not say how long it lasts. The helper finds out,
    // then goes back for the frame.
    thumbnailer.request(&[old_camera], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(old_camera, ThumbState::Ready)]);
    assert_eq!(counting.times_started(), 3);
    thumbnailer.shutdown();
}

#[cfg(unix)]
#[test]
fn a_video_that_cannot_be_opened_is_remembered_and_not_tried_again() {
    let Some(counting) = CountingHelper::real() else {
        return;
    };
    let mut fixture = Fixture::new(&[("broken.mp4", b"this is not a video".to_vec())]);
    fixture.video = Some(counting.helper());
    let broken = fixture.id("broken.mp4");
    let thumbnailer = fixture.thumbnailer(1, false);

    thumbnailer.request(&[broken], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(broken, ThumbState::Failed)]);
    assert_eq!(thumbnailer.picture(broken).unwrap(), None);
    thumbnailer.shutdown();
    drop(thumbnailer);
    let started = counting.times_started();
    assert!(started > 0);

    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    let answer = thumbnailer.request(&[broken], &[], None).unwrap();
    assert_eq!(states(&answer), [(broken, ThumbState::Failed)]);
    assert_eq!(fixture.disk.opened(), ["broken.mp4"], "it was tried again");
    assert_eq!(counting.times_started(), started, "it was tried again");
    assert_eq!(thumbnailer.progress(), Progress { done: 1, total: 1 });
    thumbnailer.shutdown();
}

#[cfg(unix)]
#[test]
fn a_cloud_only_video_is_never_opened_or_handed_to_the_helper() {
    let Some(counting) = CountingHelper::real() else {
        return;
    };
    let mut fixture = Fixture::new(&[("online.mp4", clip_bytes("phone.mp4"))]);
    fixture.video = Some(counting.helper());
    fixture.disk.mark_cloud_only("online.mp4");
    let online = fixture.id("online.mp4");
    // The background pass meets the file, and so does the window.
    let thumbnailer = fixture.thumbnailer(2, true);
    thumbnailer.wait_until_idle();
    thumbnailer.request(&[online], &[], None).unwrap();
    thumbnailer.wait_until_idle();

    let answer = thumbnailer.request(&[online], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&answer), [(online, ThumbState::Cloud)]);
    assert_eq!(thumbnailer.picture(online).unwrap(), None);
    assert_eq!(fixture.disk.opened(), [] as [&str; 0]);
    assert_eq!(counting.times_started(), 0, "the helper was started");
    assert_eq!(fixture.length_ms("online.mp4"), None);
    // Nothing is left waiting, so the status bar's count can finish.
    assert_eq!(thumbnailer.progress(), Progress { done: 1, total: 1 });

    // The user (not Lightfolder) brings the file onto this computer.
    fixture.disk.download("online.mp4");
    fixture.told();
    thumbnailer.request(&[online], &[], None).unwrap();
    thumbnailer.wait_until_idle();
    assert_eq!(states(&fixture.told()), [(online, ThumbState::Ready)]);
    assert!(thumbnailer.picture(online).unwrap().is_some());
    assert!(counting.times_started() > 0);
    thumbnailer.shutdown();
}

#[test]
fn a_helper_that_cannot_be_started_leaves_videos_as_they_were() {
    let mut fixture = Fixture::new(&[
        ("clip.mp4", clip_bytes("phone.mp4")),
        ("a.jpg", picture(400, 300, [200, 30, 30])),
    ]);
    let (clip, photo) = (fixture.id("clip.mp4"), fixture.id("a.jpg"));
    fixture.video = Some(Arc::new(VideoHelper::new(
        fixture.folder.path().join("no-such-program"),
    )));
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();

    // The video's tile shows what it showed before videos had thumbnails,
    // and the count in the status bar is not left hanging.
    assert_eq!(
        states_once_settled(&thumbnailer, &[clip, photo]),
        in_order([(clip, ThumbState::Unsupported), (photo, ThumbState::Ready)])
    );
    thumbnailer.wait_until_idle();
    let progress = thumbnailer.progress();
    assert_eq!(progress.done, progress.total);
    thumbnailer.shutdown();
    drop(thumbnailer);

    // Nothing was remembered against the video: with the helper back, it
    // gets its thumbnail.
    if !fixture.with_videos() {
        return;
    }
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();
    assert!(thumbnailer.picture(clip).unwrap().is_some());
    thumbnailer.shutdown();
}

#[test]
fn without_the_helper_videos_are_not_opened() {
    let fixture = Fixture::new(&[("clip.mp4", clip_bytes("phone.mp4"))]);
    let clip = fixture.id("clip.mp4");
    let thumbnailer = fixture.thumbnailer(1, true);
    thumbnailer.wait_until_idle();

    assert_eq!(
        states_once_settled(&thumbnailer, &[clip]),
        [(clip, ThumbState::Unsupported)]
    );
    assert_eq!(fixture.disk.opened(), [] as [&str; 0]);
    assert_eq!(thumbnailer.progress(), Progress { done: 0, total: 0 });
    thumbnailer.shutdown();
}

/// Videos have a line of their own, so a slow one holds up no photo.
#[cfg(unix)]
#[test]
fn photos_do_not_wait_for_slow_videos() {
    let slow = CountingHelper::new("exec sleep 30");
    let mut fixture = Fixture::new(&[
        ("1.mp4", clip_bytes("phone.mp4")),
        ("2.mp4", clip_bytes("phone.mp4")),
        ("3.mp4", clip_bytes("phone.mp4")),
        ("a.jpg", picture(400, 300, [200, 30, 30])),
        ("b.jpg", picture(400, 300, [30, 200, 30])),
    ]);
    fixture.video = Some(Arc::new(
        VideoHelper::new(slow.folder.path().join("helper")).with_limit(Duration::from_secs(2)),
    ));
    let ids = ["1.mp4", "2.mp4", "3.mp4", "a.jpg", "b.jpg"].map(|name| fixture.id(name));
    // One thread for photos; the videos are asked for first.
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer.request(&ids, &[], None).unwrap();

    let started = Instant::now();
    loop {
        let answer = thumbnailer.request(&ids, &[], None).unwrap();
        let ready = |id: u32| {
            answer
                .iter()
                .any(|tile| tile.id == id && tile.state == ThumbState::Ready)
        };
        if ready(ids[3]) && ready(ids[4]) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the photos were kept waiting"
        );
        thread::sleep(Duration::from_millis(5));
    }
    // Two videos at a time, and no more.
    thread::sleep(Duration::from_millis(200));
    assert_eq!(slow.times_started(), 2);

    // Each is given up on at its limit and shown as failed.
    thumbnailer.wait_until_idle();
    assert_eq!(
        states_once_settled(&thumbnailer, &ids[..3]),
        in_order([
            (ids[0], ThumbState::Failed),
            (ids[1], ThumbState::Failed),
            (ids[2], ThumbState::Failed)
        ])
    );
    thumbnailer.shutdown();
}

#[test]
fn a_cloud_only_video_is_not_opened_for_a_chosen_frame() {
    let bytes = fs::read(clip("phone.mp4")).unwrap();
    let fixture = Fixture::new(&[("IMG_7330.MOV", bytes)]);
    // The refusal happens before the helper is asked, so this holds even
    // where the helper program has not been built.
    fixture.disk.mark_cloud_only("IMG_7330.MOV");
    let thumbnailer = fixture.thumbnailer(1, false);
    let outcome = thumbnailer.export_video_frame(&fixture.path("IMG_7330.MOV"), 2_000, 320, 80);
    assert!(outcome.is_err(), "{outcome:?}");
    assert!(
        fixture.disk.opened().is_empty(),
        "a cloud-only movie was opened: {:?}",
        fixture.disk.opened()
    );
    thumbnailer.shutdown();
}

#[test]
fn a_chosen_frame_of_a_local_video_is_that_moment() {
    let bytes = fs::read(clip("phone.mp4")).unwrap();
    let mut fixture = Fixture::new(&[("clip.MOV", bytes)]);
    if !fixture.with_videos() {
        return;
    }
    let thumbnailer = fixture.thumbnailer(1, false);
    let path = fixture.path("clip.MOV");
    let (jpeg, length_ms) = thumbnailer
        .export_video_frame(&path, 2_000, 160, 80)
        .unwrap();
    assert_eq!(&jpeg[..2], [0xFF, 0xD8]);
    assert!(length_ms.is_some());
    assert_eq!(fixture.disk.opened(), ["clip.MOV"]);
    let frame = image::load_from_memory(&jpeg).unwrap().into_rgb8();
    let left = frame.get_pixel(frame.width() / 4, frame.height() / 2);
    assert!(
        left[0] > 140 && left[1] < 110 && left[2] < 110,
        "the chosen frame is {left:?}, not the red of the later moment"
    );
    thumbnailer.shutdown();
}

fn wait_until_opened(disk: &TestDisk) -> Vec<String> {
    let start = std::time::Instant::now();
    loop {
        let opened = disk.opened();
        if !opened.is_empty() {
            return opened;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "a file was not opened"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_scroll_drops_a_tile_that_has_not_been_started() {
    let fixture = Fixture::new(&[
        ("a.jpg", picture(8, 8, [1, 2, 3])),
        ("b.jpg", picture(8, 8, [4, 5, 6])),
        ("c.jpg", picture(8, 8, [7, 8, 9])),
    ]);
    let a = fixture.id("a.jpg");
    let b = fixture.id("b.jpg");
    let c = fixture.id("c.jpg");
    fixture.disk.hold();
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer.request(&[a, b], &[], None).unwrap();
    assert_eq!(wait_until_opened(&fixture.disk), ["a.jpg"]);
    thumbnailer.request(&[c], &[], None).unwrap();
    fixture.disk.release();
    thumbnailer.wait_until_idle();
    assert_eq!(fixture.disk.opened(), ["a.jpg", "c.jpg"]);
    thumbnailer.shutdown();
}

#[test]
fn a_tile_on_screen_is_opened_before_the_next_backlog_file() {
    let files: Vec<(&str, Vec<u8>)> = ["a", "b", "c", "d", "e", "f"]
        .into_iter()
        .map(|name| {
            (
                match name {
                    "a" => "a.jpg",
                    "b" => "b.jpg",
                    "c" => "c.jpg",
                    "d" => "d.jpg",
                    "e" => "e.jpg",
                    _ => "f.jpg",
                },
                picture(8, 8, [1, 2, 3]),
            )
        })
        .collect();
    let fixture = Fixture::new(&files);
    fixture.disk.hold();
    let thumbnailer = fixture.thumbnailer(1, true);
    let opened = wait_until_opened(&fixture.disk);
    assert_eq!(opened.len(), 1);
    let wanted = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg"]
        .into_iter()
        .find(|name| *name != opened[0])
        .unwrap();
    thumbnailer
        .request(&[fixture.id(wanted)], &[], None)
        .unwrap();
    fixture.disk.release();
    let start = std::time::Instant::now();
    let next = loop {
        let opened = fixture.disk.opened();
        if opened.len() >= 2 {
            break opened;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(next[1], wanted);
    thumbnailer.shutdown();
}

#[test]
fn asking_for_the_screen_stays_quick_in_a_huge_library() {
    let fixture = Fixture::new(&[("held.jpg", picture(8, 8, [1, 2, 3]))]);
    let folder_id: i64 = fixture
        .library
        .index
        .read(|connection| {
            connection.query_row(
                "SELECT folder_id FROM items WHERE name = 'held.jpg'",
                [],
                |row| row.get(0),
            )
        })
        .unwrap();
    fixture
        .library
        .index
        .write(move |connection| {
            let mut insert = connection.prepare(
                "INSERT INTO items (folder_id, name, kind, size, modified_ns)
                 VALUES (?1, ?2, 0, 100, 1)",
            )?;
            for number in 0..120_000 {
                insert.execute(rusqlite::params![folder_id, format!("extra-{number}.jpg")])?;
            }
            Ok(())
        })
        .unwrap();
    let ids: Vec<u32> = fixture
        .library
        .index
        .read(|connection| {
            let mut statement = connection
                .prepare("SELECT id FROM items WHERE name != 'held.jpg' ORDER BY id LIMIT 40")?;
            let rows = statement.query_map([], |row| row.get::<_, i64>(0))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(u32::try_from(row?).unwrap());
            }
            Ok(ids)
        })
        .unwrap();
    assert_eq!(ids.len(), 40);

    fixture.disk.hold();
    let thumbnailer = fixture.thumbnailer(1, false);
    thumbnailer
        .request(&[fixture.id("held.jpg")], &[], None)
        .unwrap();
    wait_until_opened(&fixture.disk);

    let start = std::time::Instant::now();
    let answer = thumbnailer.request(&ids, &[], None).unwrap();
    let took = start.elapsed();
    assert_eq!(answer.len(), 40);
    assert!(
        took < Duration::from_millis(750),
        "a screenful took {took:?}"
    );
    fixture.disk.release();
    thumbnailer.shutdown();
}

#[test]
fn no_limits_lets_background_thumbnails_run_together() {
    let pace = crate::pace::Pace::gentle();
    if pace.max_processors() < 2 {
        return;
    }
    pace.set_processors(1);
    pace.set_unlimited(true);
    let files: Vec<(&str, Vec<u8>)> = ["a", "b", "c", "d"]
        .into_iter()
        .map(|name| {
            (
                match name {
                    "a" => "a.jpg",
                    "b" => "b.jpg",
                    "c" => "c.jpg",
                    _ => "d.jpg",
                },
                picture(8, 8, [9, 8, 7]),
            )
        })
        .collect();
    let fixture = Fixture::new(&files);
    fixture.disk.hold();
    let events = fixture.events.clone();
    let thumbnailer = Thumbnailer::open(
        fixture.library.clone(),
        &fixture.folder.path().join("thumbs.db"),
        std::sync::Arc::new(move |event| events.lock().unwrap().push(event)),
        ThumbnailerOptions {
            workers: 1,
            tile_workers: 0,
            background: true,
            video: None,
            disk: fixture.disk.clone(),
            replan_after: Duration::ZERO,
            recheck_after: Duration::ZERO,
            picture_limits: None,
            pace: Some(pace),
        },
    )
    .unwrap();
    let start = std::time::Instant::now();
    let opened = loop {
        let opened = fixture.disk.opened();
        if opened.len() >= 2 {
            break opened;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "only opened {opened:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(opened.len() >= 2, "{opened:?}");
    fixture.disk.release();
    thumbnailer.shutdown();
}
