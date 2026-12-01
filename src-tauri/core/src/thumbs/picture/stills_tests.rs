//! Thumbnails of the kinds of still picture beyond the common ones:
//! iPhone photos and their relations, camera RAW files, JPEG XL,
//! Photoshop files, and the older kinds the helper program opens.
//!
//! Every picture here is the same four quarters (red and green above,
//! blue and yellow below), so that a thumbnail turned or mirrored the
//! wrong way, or with its colours mixed up, shows at once.

use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use image::Rgb;

use super::*;
use crate::stills::raw::tests::{self as raw_files, Shape, colours_of, quarters};
use crate::thumbs::video::testing::helper;

fn asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/stills")
        .join(name)
}

fn thumbnail_with(
    path: &Path,
    helper: Option<&VideoHelper>,
    large: &LargePictures,
) -> Result<RgbImage, MakeError> {
    let name = path.file_name().unwrap().to_str().unwrap();
    let jpeg = make_thumbnail(File::open(path).unwrap(), name, helper, large)?;
    assert_eq!(&jpeg[..2], [0xFF, 0xD8], "a thumbnail is always a JPEG");
    Ok(image::load_from_memory(&jpeg).unwrap().into_rgb8())
}

fn thumbnail_of(path: &Path, helper: Option<&VideoHelper>) -> Result<RgbImage, MakeError> {
    thumbnail_with(path, helper, &LargePictures::default())
}

/// The thumbnail of a file called `name` that holds `contents`.
fn thumbnail_of_file(
    name: &str,
    contents: &[u8],
    helper: Option<&VideoHelper>,
) -> Result<RgbImage, MakeError> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    std::fs::write(&path, contents).unwrap();
    thumbnail_of(&path, helper)
}

/// A computer on which one picture may take this many bytes of memory.
fn computer_with(bytes: u64) -> LargePictures {
    LargePictures::with_limits(bytes, bytes)
}

#[test]
fn iphone_photos_and_their_relations_come_out_upright() {
    let Some(helper) = helper() else {
        return;
    };
    for (name, size, colours) in [
        // In four parts and turned, as an iPhone stores a photo taken
        // upright.
        ("phone.heic", (229, 320), "BRYG"),
        // Stored whole and turned the other way, as a camera does.
        ("camera.heic", (213, 320), "GYRB"),
        // Small enough to be shown as it is.
        ("plain.heic", (256, 192), "RGBY"),
        ("picture.avif", (320, 240), "RGBY"),
    ] {
        let thumbnail = thumbnail_of(&asset(name), Some(&helper))
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));

        assert_eq!(thumbnail.dimensions(), size, "{name}");
        assert_eq!(colours_of(&thumbnail), colours, "{name}");
    }
}

#[test]
fn a_photos_own_small_copy_is_opened_in_place_of_the_photo() {
    let Some(helper) = helper() else {
        return;
    };
    // The small copy in this file has a white square in its middle,
    // which the photo itself has not.
    let thumbnail = thumbnail_of(&asset("camera.heic"), Some(&helper)).unwrap();

    let middle = thumbnail.get_pixel(106, 160);
    assert!(middle.0.iter().all(|part| *part > 215), "{middle:?}");
    // The padding cameras add around a small copy is cut away: colour
    // right to the edges.
    for (x, y, colour) in [(2, 2, 'G'), (210, 2, 'Y'), (2, 317, 'R'), (210, 317, 'B')] {
        let corner = image::imageops::crop_imm(&thumbnail, x - 2, y - 2, 4, 4).to_image();
        assert_eq!(
            colours_of(&corner),
            colour.to_string().repeat(4),
            "at {x}, {y}"
        );
    }

    // On a computer too small to open the photo itself, the small copy
    // still gives its thumbnail.
    let small = thumbnail_with(
        &asset("camera.heic"),
        Some(&helper),
        &computer_with(1 << 16),
    );
    assert_eq!(small.unwrap().dimensions(), (213, 320));
}

#[test]
fn jpeg_xl_pictures_are_read() {
    // The last carries camera's notes that say "turned"; the picture
    // says it is not, and is believed.
    for name in ["bare.jxl", "boxed.jxl", "noted.jxl"] {
        let thumbnail = thumbnail_of(&asset(name), None).unwrap();

        assert_eq!(thumbnail.dimensions(), (320, 240), "{name}");
        assert_eq!(colours_of(&thumbnail), "RGBY", "{name}");
    }

    // One that says it is to be shown turned a quarter turn clockwise.
    let thumbnail = thumbnail_of(&asset("turned.jxl"), None).unwrap();
    assert_eq!(thumbnail.dimensions(), (240, 320));
    assert_eq!(colours_of(&thumbnail), "BRYG");
}

#[test]
fn photoshop_files_are_read() {
    for name in [
        "layers.psd",
        "deep.psd",
        "print.psd",
        "few-colours.psd",
        "lab.psd",
        "large-kind.psb",
    ] {
        let thumbnail = thumbnail_of(&asset(name), None).unwrap();

        assert_eq!(thumbnail.dimensions(), (64, 48), "{name}");
        assert_eq!(colours_of(&thumbnail), "RGBY", "{name}");
    }
    let grey = thumbnail_of(&asset("grey.psd"), None).unwrap();
    assert_eq!(grey.dimensions(), (64, 48));
}

#[test]
fn older_kinds_of_picture_are_read_by_the_helper() {
    let Some(helper) = helper() else {
        return;
    };
    for (name, size) in [
        ("other.jp2", (64, 48)),
        ("other.j2k", (64, 48)),
        ("other.pcx", (64, 48)),
        ("other.sgi", (64, 48)),
        ("other.ras", (64, 48)),
        ("other.dpx", (64, 48)),
        ("other.pict", (64, 48)),
        ("other.xpm", (64, 48)),
        ("other.xwd", (64, 48)),
        ("picture.dds", (64, 48)),
        ("photo-cd.pcd", (320, 213)),
    ] {
        let thumbnail = thumbnail_of(&asset(name), Some(&helper))
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));

        assert_eq!(thumbnail.dimensions(), size, "{name}");
        assert_eq!(colours_of(&thumbnail), "RGBY", "{name}");
    }

    // A kind with black and white only.
    let thumbnail = thumbnail_of(&asset("other.xbm"), Some(&helper)).unwrap();
    assert_eq!(thumbnail.dimensions(), (64, 48));
}

#[test]
fn icons_and_the_other_kinds_the_core_reads_itself_are_read() {
    let picture = DynamicImage::ImageRgb8(quarters(200, 150));
    let encoded = |picture: &DynamicImage, format: ImageFormat| {
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    };
    // Kinds that count light itself, in fractions.
    let light = DynamicImage::ImageRgb32F(picture.to_rgb32f());
    // An icon always says how see-through each pixel is.
    let icon = DynamicImage::ImageRgba8(picture.to_rgba8());
    for (name, contents) in [
        ("a.ico", encoded(&icon, ImageFormat::Ico)),
        ("a.tga", encoded(&picture, ImageFormat::Tga)),
        ("a.ppm", encoded(&picture, ImageFormat::Pnm)),
        ("a.qoi", encoded(&picture, ImageFormat::Qoi)),
        ("a.hdr", encoded(&light, ImageFormat::Hdr)),
        ("a.exr", encoded(&light, ImageFormat::OpenExr)),
    ] {
        let thumbnail = thumbnail_of_file(name, &contents, None)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));

        assert_eq!(thumbnail.dimensions(), (200, 150), "{name}");
        assert_eq!(colours_of(&thumbnail), "RGBY", "{name}");
    }
}

#[test]
fn an_icon_whose_large_picture_has_no_see_through_layer_is_read_all_the_same() {
    // As programs other than Windows's own write them: the pictures are
    // PNGs of plain red, green and blue. The larger one is shown.
    let png = |width, height| {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(quarters(width, height))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    };
    let (small, large) = (png(32, 24), png(200, 150));
    let entry = |width: u8, height: u8, picture: &[u8], place: u32| {
        let mut entry = vec![width, height, 0, 0, 1, 0, 24, 0];
        entry.extend((picture.len() as u32).to_le_bytes());
        entry.extend(place.to_le_bytes());
        entry
    };
    let mut icon = vec![0, 0, 1, 0, 2, 0];
    icon.extend(entry(32, 24, &small, 38));
    icon.extend(entry(200, 150, &large, 38 + small.len() as u32));
    icon.extend(&small);
    icon.extend(&large);

    let thumbnail = thumbnail_of_file("a.ico", &icon, None).unwrap();
    assert_eq!(thumbnail.dimensions(), (200, 150));
    assert_eq!(colours_of(&thumbnail), "RGBY");

    // Cut short, or pointing outside itself, it is damage and no more.
    let mut astray = icon.clone();
    astray[34..38].copy_from_slice(&u32::MAX.to_le_bytes());
    for damaged in [&icon[..icon.len() - 40], &icon[..30], &astray[..]] {
        let outcome = thumbnail_of_file("a.ico", damaged, None);
        assert!(matches!(outcome, Err(MakeError::Picture(_))), "{outcome:?}");
    }
}

#[test]
fn a_camera_raw_file_shows_the_picture_the_camera_stored_in_it_the_right_way_up() {
    for (name, file, size, colours) in [
        // The camera's note says 8: its right side was up.
        (
            "a.cr2",
            raw_files::ordinary(Shape::ORDINARY),
            (213, 320),
            "GYRB",
        ),
        (
            "a.nef",
            raw_files::ordinary(Shape::OTHER_WAY_ROUND),
            (213, 320),
            "GYRB",
        ),
        (
            "big.dng",
            raw_files::ordinary(Shape::BIG),
            (213, 320),
            "GYRB",
        ),
        // Rows of pixels, and the note says 6: its left side was up.
        ("a.mef", raw_files::plain_rows(), (160, 240), "BRYG"),
        ("a.rw2", raw_files::panasonic(), (320, 240), "RGBY"),
        // The note is in the stored JPEG alone.
        ("a.raf", raw_files::fujifilm(), (213, 320), "BRYG"),
        ("a.x3f", raw_files::sigma(false, false), (213, 320), "BRYG"),
        (
            "newer.x3f",
            raw_files::sigma(true, false),
            (213, 320),
            "BRYG",
        ),
        (
            "oldest.x3f",
            raw_files::sigma(false, true),
            (100, 150),
            "BRYG",
        ),
        ("a.crw", raw_files::canon_oldest(), (213, 320), "GYRB"),
        ("a.cr3", raw_files::canon_newest(), (213, 320), "BRYG"),
        ("a.mrw", raw_files::minolta(false), (320, 240), "RGBY"),
        ("older.mrw", raw_files::minolta(true), (320, 240), "RGBY"),
    ] {
        let thumbnail = thumbnail_of_file(name, &file, None)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));

        assert_eq!(thumbnail.dimensions(), size, "{name}");
        assert_eq!(colours_of(&thumbnail), colours, "{name}");
    }
}

#[test]
fn a_phones_raw_file_with_no_picture_in_it_is_shown_from_the_sensors_record() {
    let thumbnail = thumbnail_of_file("phone.dng", &raw_files::phone(), None).unwrap();

    // The photo is 384 by 288 cells; held upright.
    assert_eq!(thumbnail.dimensions(), (144, 192));
    assert_eq!(colours_of(&thumbnail), "BRYG");
}

#[test]
fn a_raw_file_with_nothing_to_show_is_refused_for_good() {
    // The tables of a RAW file whose sensor record is packed, and no
    // picture beside it.
    let file = raw_files::tiff_file(
        Shape::ORDINARY,
        &raw_files::Table::of(vec![
            (0x0100, raw_files::Value::Long(vec![4000])),
            (0x0101, raw_files::Value::Long(vec![3000])),
            (0x0103, raw_files::Value::Short(vec![34892])),
            (0x0110, raw_files::Value::Text("Action camera")),
        ]),
    );

    for (name, contents) in [
        ("a.gpr", &file[..]),
        ("a.nef", b"not a RAW file at all"),
        ("a.cr2", b""),
    ] {
        let outcome = thumbnail_of_file(name, contents, None);

        assert!(
            matches!(outcome, Err(MakeError::Picture(_))),
            "{name}: {outcome:?}"
        );
    }
}

#[test]
fn without_the_helper_its_kinds_wait_and_nothing_else_is_held_up() {
    // An iPhone photo, known by its contents whatever it is called.
    for name in ["phone.heic", "picture.avif"] {
        let outcome = thumbnail_of(&asset(name), None);
        assert!(
            matches!(outcome, Err(MakeError::NoHelper)),
            "{name}: {outcome:?}"
        );
    }
    let heic = std::fs::read(asset("plain.heic")).unwrap();
    let outcome = thumbnail_of_file("renamed.jpg", &heic, None);
    assert!(matches!(outcome, Err(MakeError::NoHelper)), "{outcome:?}");

    // A kind only the helper knows, by its name.
    let outcome = thumbnail_of(&asset("other.pcx"), None);
    assert!(matches!(outcome, Err(MakeError::NoHelper)), "{outcome:?}");

    // A file that is no picture, under a name the core reads itself, is
    // refused for good as it always was.
    let outcome = thumbnail_of_file("a.jpg", b"this is not a picture", None);
    assert!(matches!(outcome, Err(MakeError::Picture(_))), "{outcome:?}");
}

#[test]
fn a_file_the_helper_cannot_read_is_refused_for_good() {
    let Some(helper) = helper() else {
        return;
    };
    let heic = std::fs::read(asset("plain.heic")).unwrap();
    for (name, contents) in [
        ("a.jpg", &b"this is not a picture"[..]),
        ("a.pcx", b"nor is this"),
        ("a.jp2", b""),
        // An iPhone photo cut off before its picture.
        ("cut.heic", &heic[..heic.len() / 3]),
    ] {
        let outcome = thumbnail_of_file(name, contents, Some(&helper));

        assert!(
            matches!(outcome, Err(MakeError::Picture(_))),
            "{name}: {outcome:?}"
        );
    }
    assert!(helper.works(), "a bad file is no fault of the helper's");
}

#[test]
fn a_picture_too_large_for_this_computer_is_refused_without_being_opened() {
    let helper = helper();

    // 400 by 300 at 40 bytes a pixel is 4.8 MB.
    let outcome = thumbnail_with(&asset("bare.jxl"), None, &computer_with(1 << 20));
    assert!(
        matches!(outcome, Err(MakeError::TooLarge(needed)) if needed == 400 * 300 * 40),
        "{outcome:?}"
    );

    let Some(helper) = helper else {
        return;
    };
    // 256 by 192 at 8 bytes a pixel is 393 KB.
    let outcome = thumbnail_with(&asset("plain.heic"), Some(&helper), &computer_with(1 << 16));
    assert!(
        matches!(outcome, Err(MakeError::TooLarge(needed)) if needed == 256 * 192 * 8),
        "{outcome:?}"
    );
    // In four parts: the size the file gives is what counts.
    let outcome = thumbnail_with(&asset("phone.heic"), Some(&helper), &computer_with(1 << 16));
    assert!(
        matches!(outcome, Err(MakeError::TooLarge(_))),
        "{outcome:?}"
    );

    // A kind whose size is not known beforehand: the helper is told the
    // most it may open, and stops there. 64 by 48 is 3,072 pixels; a
    // thirty-second of a megabyte allows 2,048.
    let outcome = thumbnail_with(&asset("other.pcx"), Some(&helper), &computer_with(1 << 15));
    assert!(
        matches!(outcome, Err(MakeError::TooLarge(_))),
        "{outcome:?}"
    );
    let allowed = thumbnail_with(&asset("other.pcx"), Some(&helper), &computer_with(1 << 16));
    assert_eq!(allowed.unwrap().dimensions(), (64, 48));
    assert!(helper.works());
}

#[test]
fn the_helpers_runs_share_a_fixed_amount_of_memory() {
    // Room for a megabyte in all.
    let large = &computer_with(1 << 20);
    let running = AtomicUsize::new(0);
    let most_at_once = AtomicUsize::new(0);
    let work = &|| {
        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
        most_at_once.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(15));
        running.fetch_sub(1, Ordering::SeqCst);
    };

    // Four that need 600 KB each go one after another.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| large.with_helper_room(Some(600_000), work));
        }
    });
    assert_eq!(most_at_once.swap(0, Ordering::SeqCst), 1);

    // So do pictures of unknown size, and ones larger than all the room
    // there is.
    std::thread::scope(|scope| {
        for needed in [None, None, Some(5_000_000), Some(100)] {
            scope.spawn(move || large.with_helper_room(needed, work));
        }
    });
    assert_eq!(most_at_once.swap(0, Ordering::SeqCst), 1);

    // Three that need 300 KB each run together: each waits here for the
    // other two, which would never come if they were held back.
    let together = Barrier::new(3);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                large.with_helper_room(Some(300_000), || {
                    together.wait();
                })
            });
        }
    });

    // The room is given back even when the work falls over.
    let fell = std::thread::scope(|scope| {
        scope
            .spawn(|| large.with_helper_room(None, || panic!("fell over")))
            .join()
    });
    assert!(fell.is_err());
    large.with_helper_room(None, || ());
}

#[test]
fn the_thumbnail_of_a_see_through_or_odd_picture_is_still_a_plain_jpeg() {
    // Whatever the kind, what comes out is an ordinary colour JPEG no
    // larger than a thumbnail.
    for name in ["bare.jxl", "layers.psd", "grey.psd"] {
        let jpeg = make_thumbnail(
            File::open(asset(name)).unwrap(),
            name,
            None,
            &LargePictures::default(),
        )
        .unwrap();
        let picture = image::load_from_memory(&jpeg).unwrap();

        assert_eq!(picture.color(), image::ColorType::Rgb8, "{name}");
        assert!(picture.width() <= THUMBNAIL_SIDE && picture.height() <= THUMBNAIL_SIDE);
        assert_ne!(picture.to_rgb8().get_pixel(0, 0), &Rgb([0, 0, 0]), "{name}");
    }
}
