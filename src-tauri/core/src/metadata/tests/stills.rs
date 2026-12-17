//! The details of the less common kinds of still picture: iPhone photos
//! and their relations, camera RAW files, Photoshop files and the rest.

use super::*;
use crate::stills::raw::tests as raw_files;

/// One of the still pictures kept with the tests. Other programs wrote
/// them (see `assets/stills/make-stills.sh`).
fn still(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/stills")
        .join(name);
    fs::read(path).unwrap()
}

/// What the phone that "took" the test pictures wrote in them.
fn the_phones_notes() -> FileDetails {
    FileDetails {
        date: Some((wall_clock(2024, 5, 17, 14, 3, 59), DateSource::Taken)),
        camera_make: Some("Lightfolder".into()),
        camera_model: Some("Test Phone 7".into()),
        lens: Some("Test Phone 7 back camera 5.1mm f/1.8".into()),
        exposure_s: Some(1.0 / 250.0),
        f_number: Some(1.8),
        iso: Some(64),
        focal_length_mm: Some(5.1),
        latitude: Some(47.6205),
        longitude: Some(-122.3493),
        ..FileDetails::default()
    }
}

/// What the cameras that "took" the test RAW files wrote in them.
fn the_cameras_notes(make: &str, model: &str) -> FileDetails {
    FileDetails {
        date: Some((wall_clock(2021, 6, 12, 9, 30, 15), DateSource::Taken)),
        camera_make: Some(make.into()),
        camera_model: Some(model.into()),
        lens: Some("50mm F1.8".into()),
        exposure_s: Some(1.0 / 250.0),
        f_number: Some(2.8),
        iso: Some(400),
        focal_length_mm: Some(50.0),
        latitude: Some(47.6205),
        longitude: Some(-122.3493),
        ..FileDetails::default()
    }
}

#[test]
fn an_iphone_photo_gives_its_notes_its_size_and_the_way_up_the_file_says() {
    // The camera's note says "turned" (6) in both files. It is the file's
    // own word that counts, which for the second is the other way (8).
    for (name, size, turned) in [
        ("phone.heic", (448, 320), 6),
        ("camera.heic", (480, 320), 8),
    ] {
        assert_eq!(
            details_of(name, &still(name)),
            FileDetails {
                width: Some(size.0),
                height: Some(size.1),
                orientation: Some(turned),
                ..the_phones_notes()
            },
            "{name}"
        );
    }
}

#[test]
fn a_picture_of_the_same_family_with_no_notes_gives_its_size() {
    for (name, size) in [("plain.heic", (256, 192)), ("picture.avif", (400, 300))] {
        assert_eq!(
            details_of(name, &still(name)),
            FileDetails {
                width: Some(size.0),
                height: Some(size.1),
                // Upright, on the file's own word.
                orientation: Some(1),
                ..FileDetails::default()
            },
            "{name}"
        );
    }
}

#[test]
fn the_other_kinds_of_picture_give_their_size() {
    for (name, size) in [
        ("bare.jxl", Some((400, 300))),
        ("boxed.jxl", Some((400, 300))),
        ("deep.psd", Some((64, 48))),
        ("print.psd", Some((64, 48))),
        ("grey.psd", Some((64, 48))),
        ("few-colours.psd", Some((64, 48))),
        ("lab.psd", Some((64, 48))),
        ("large-kind.psb", Some((64, 48))),
        ("other.jp2", Some((64, 48))),
        ("other.j2k", Some((64, 48))),
        ("picture.dds", Some((64, 48))),
        ("other.sgi", Some((64, 48))),
        ("other.ras", Some((64, 48))),
        ("other.dpx", Some((64, 48))),
        ("other.pcx", Some((64, 48))),
        ("other.xwd", Some((64, 48))),
        // Kinds that keep their size where it is not worth looking: the
        // thumbnail shows, and the size is left out.
        ("other.xbm", None),
        ("other.xpm", None),
        ("other.pict", None),
        ("photo-cd.pcd", None),
    ] {
        assert_eq!(
            details_of(name, &still(name)),
            FileDetails {
                width: size.map(|size| size.0),
                height: size.map(|size| size.1),
                ..FileDetails::default()
            },
            "{name}"
        );
    }
}

#[test]
fn a_jpeg_xl_picture_says_which_way_up_it_goes() {
    assert_eq!(
        details_of("turned.jxl", &still("turned.jxl")),
        FileDetails {
            width: Some(400),
            height: Some(300),
            orientation: Some(6),
            ..FileDetails::default()
        }
    );
}

#[test]
fn a_jpeg_xl_picture_gives_the_cameras_notes_but_says_itself_which_way_up_it_goes() {
    // The notes say "turned" (6), carried over from the camera. The
    // picture says it is to be shown as it is, and that is what counts.
    assert_eq!(
        details_of("noted.jxl", &still("noted.jxl")),
        FileDetails {
            width: Some(400),
            height: Some(300),
            orientation: None,
            ..the_phones_notes()
        }
    );

    // Notes that are cut short, or point outside the file, give nothing
    // and do no harm.
    let whole = still("noted.jxl");
    let notes = whole.windows(4).position(|name| name == b"Exif").unwrap();
    let mut wild = whole.clone();
    wild[notes + 4..notes + 8].copy_from_slice(&u32::MAX.to_be_bytes());
    for damaged in [&whole[..notes + 20], &wild[..]] {
        assert_eq!(
            details_of("noted.jxl", damaged),
            FileDetails {
                width: Some(400),
                height: Some(300),
                ..FileDetails::default()
            }
        );
    }
}

#[test]
fn a_photoshop_file_saved_from_a_photo_keeps_the_cameras_notes_but_is_not_turned() {
    // The notes say "turned" (6), carried over from the camera. Photoshop
    // stores the picture the way it is to be seen.
    assert_eq!(
        details_of("layers.psd", &still("layers.psd")),
        FileDetails {
            width: Some(64),
            height: Some(48),
            orientation: None,
            ..the_phones_notes()
        }
    );
}

#[test]
fn a_camera_raw_file_gives_its_notes_and_the_size_of_the_photo_not_of_the_preview() {
    use raw_files::Shape;
    for (name, contents, expected) in [
        // The three ways a TIFF file can be written.
        (
            "IMG_0001.CR2",
            raw_files::ordinary(Shape::ORDINARY),
            FileDetails {
                width: Some(6000),
                height: Some(4000),
                orientation: Some(8),
                ..the_cameras_notes("Canon", "Canon EOS Test")
            },
        ),
        (
            "DSC_0001.NEF",
            raw_files::ordinary(Shape::OTHER_WAY_ROUND),
            FileDetails {
                width: Some(6000),
                height: Some(4000),
                orientation: Some(8),
                ..the_cameras_notes("Canon", "Canon EOS Test")
            },
        ),
        (
            "big.dng",
            raw_files::ordinary(Shape::BIG),
            FileDetails {
                width: Some(6000),
                height: Some(4000),
                orientation: Some(8),
                ..the_cameras_notes("Canon", "Canon EOS Test")
            },
        ),
        (
            "P1000001.RW2",
            raw_files::panasonic(),
            FileDetails {
                width: Some(4000),
                height: Some(3000),
                orientation: Some(1),
                iso: Some(200),
                ..the_cameras_notes("Panasonic", "DMC-TEST")
            },
        ),
        // Fujifilm: the size written among the notes is the preview's.
        // The photo's own is elsewhere in the file.
        (
            "DSCF0001.RAF",
            raw_files::fujifilm(),
            FileDetails {
                width: Some(6000),
                height: Some(4000),
                orientation: Some(6),
                ..the_cameras_notes("FUJIFILM", "X-TEST")
            },
        ),
        (
            "SDIM0001.X3F",
            raw_files::sigma(true, false),
            FileDetails {
                width: Some(2640),
                height: Some(1760),
                orientation: Some(6),
                ..the_cameras_notes("SIGMA", "SIGMA TEST")
            },
        ),
        (
            "PICT0001.MRW",
            raw_files::minolta(true),
            FileDetails {
                width: Some(3008),
                height: Some(2000),
                orientation: Some(1),
                // These cameras knew nothing of where they were.
                latitude: None,
                longitude: None,
                ..the_cameras_notes("KONICA MINOLTA", "MINOLTA TEST")
            },
        ),
        // A phone's RAW file: the part of the sensor that is the photo.
        (
            "PXL_0001.dng",
            raw_files::phone(),
            FileDetails {
                width: Some(384),
                height: Some(288),
                orientation: Some(6),
                latitude: None,
                longitude: None,
                ..the_cameras_notes("Google", "Test Phone")
            },
        ),
    ] {
        assert_eq!(details_of(name, &contents), expected, "{name}");
    }
}

#[test]
fn raw_files_that_say_little_give_what_they_have() {
    // A digital back's file: one date for the whole file and no settings.
    let details = details_of("back.mef", &raw_files::plain_rows());
    assert_eq!(
        details,
        FileDetails {
            date: Some((wall_clock(2021, 6, 12, 9, 30, 15), DateSource::Taken)),
            width: Some(4016),
            height: Some(2672),
            orientation: Some(6),
            camera_make: Some("Mamiya-OP Co.,Ltd.".into()),
            camera_model: Some("MAMIYA TEST".into()),
            ..FileDetails::default()
        }
    );

    // Canon's oldest layout: the camera's settings are not read from it.
    let details = details_of("CRW_0001.CRW", &raw_files::canon_oldest());
    assert_eq!(
        details,
        FileDetails {
            date: Some((wall_clock(2021, 6, 12, 9, 30, 15), DateSource::Taken)),
            width: Some(3072),
            height: Some(2048),
            orientation: Some(8),
            camera_make: Some("Canon".into()),
            camera_model: Some("Canon EOS OLD".into()),
            ..FileDetails::default()
        }
    );

    // The oldest Sigma cameras wrote nothing but the picture's shape.
    let details = details_of("SDIM0002.X3F", &raw_files::sigma(false, true));
    assert_eq!(
        details,
        FileDetails {
            width: Some(2640),
            height: Some(1760),
            orientation: Some(6),
            ..FileDetails::default()
        }
    );

    // Canon's newest layout. (This test file has only the box that says
    // which way up the camera was held; a real one has the rest too.)
    let details = details_of("IMG_0001.CR3", &raw_files::canon_newest());
    assert_eq!(details.orientation, Some(6));
}

#[test]
fn a_file_named_as_one_kind_but_holding_another_is_read_as_what_it_holds() {
    // A phone's JPEG given a RAW file's name, and an iPhone photo given a
    // JPEG's.
    let details = details_of("DSCF0001.RAF", CAMERA_JPG);
    assert_eq!((details.width, details.height), (Some(60), Some(40)));
    assert_eq!(
        details.camera_model.as_deref(),
        Some("Canon EOS 5D Mark II")
    );

    let details = details_of("IMG_0001.JPG", &still("phone.heic"));
    assert_eq!(
        details,
        FileDetails {
            width: Some(448),
            height: Some(320),
            orientation: Some(6),
            ..the_phones_notes()
        }
    );
}

#[test]
fn damaged_files_of_the_newer_kinds_give_no_details_and_no_error() {
    let mut files: Vec<(&str, Vec<u8>)> = [
        "phone.heic",
        "camera.heic",
        "picture.avif",
        "boxed.jxl",
        "layers.psd",
        "other.jp2",
        "other.dpx",
    ]
    .into_iter()
    .map(|name| (name, still(name)))
    .collect();
    files.extend([
        ("a.cr2", raw_files::ordinary(raw_files::Shape::ORDINARY)),
        ("a.dng", raw_files::phone()),
        ("a.rw2", raw_files::panasonic()),
        ("a.raf", raw_files::fujifilm()),
        ("a.x3f", raw_files::sigma(true, false)),
        ("a.crw", raw_files::canon_oldest()),
        ("a.cr3", raw_files::canon_newest()),
        ("a.mrw", raw_files::minolta(false)),
    ]);
    let folder = tempfile::tempdir().unwrap();
    let mut reader = Reader::default();
    for (name, contents) in files {
        // Cut short at every few bytes, and with stretches overwritten.
        let step = (contents.len() / 40).max(1);
        let mut damaged: Vec<Vec<u8>> = (0..contents.len())
            .step_by(step)
            .map(|length| contents[..length].to_vec())
            .collect();
        for start in (16..contents.len()).step_by(step) {
            let mut muddled = contents.clone();
            for byte in muddled.iter_mut().skip(start).take(24) {
                *byte = 0xFF;
            }
            damaged.push(muddled);
        }
        let path = folder.path().join(name);
        for bytes in damaged {
            fs::write(&path, &bytes).unwrap();
            let file = File::open(&path).unwrap();
            // Whatever is found, reading ends, without an error, and
            // within the limit on how much of a file is read.
            reader.read(&file, name, zone()).unwrap();
            assert!(reader.bytes_read <= 16 * 1024 * 1024, "{name}");
        }
    }
}

#[test]
fn only_a_small_part_of_a_large_raw_file_is_read() {
    // A RAW file of 60 MB, as a camera's are: the notes and the stored
    // picture at the start, the sensor's record after them.
    let contents = raw_files::ordinary(raw_files::Shape::ORDINARY);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("IMG_0001.CR2");
    fs::write(&path, &contents).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(60 * 1024 * 1024)
        .unwrap();

    let mut reader = Reader::default();
    let details = reader
        .read(&File::open(&path).unwrap(), "IMG_0001.CR2", zone())
        .unwrap();

    assert_eq!((details.width, details.height), (Some(6000), Some(4000)));
    assert!(
        reader.bytes_read < 256 * 1024,
        "{} bytes were read",
        reader.bytes_read
    );
}

#[test]
fn cloud_only_files_of_the_newer_kinds_are_never_opened_for_their_details() {
    let phone = still("phone.heic");
    let poster = still("layers.psd");
    let new = still("boxed.jxl");
    let scan = still("other.jp2");
    let raw = raw_files::ordinary(raw_files::Shape::ORDINARY);
    let fuji = raw_files::fujifilm();
    let files: [(&str, &[u8]); 7] = [
        ("IMG_0001.HEIC", &phone),
        ("poster.psd", &poster),
        ("new.jxl", &new),
        ("scan.jp2", &scan),
        ("IMG_0002.CR2", &raw),
        ("DSCF0003.RAF", &fuji),
        ("plain.jpg", PLAIN_JPG),
    ];
    let fixture = Fixture::new(&files);
    let names: Vec<&str> = files[..6].iter().map(|(name, _)| *name).collect();
    for name in &names {
        fixture.disk.mark_cloud_only(name);
    }
    let ids: Vec<u32> = names.iter().map(|name| fixture.id(name)).collect();
    let reader = fixture.reader(true);
    reader.wait_until_idle();

    // In the background, on screen, and when asked about: never opened.
    reader.look_at(&ids, &[], None).unwrap();
    reader.wait_until_idle();
    for id in &ids {
        let properties = reader.properties(*id).unwrap().unwrap();
        assert_eq!(properties.details, DetailsState::Cloud);
        assert_eq!(properties.camera, None);
    }
    reader.library_changed();
    reader.wait_until_idle();
    assert_eq!(fixture.disk.opened(), ["plain.jpg"]);
    assert_eq!(reader.tally().unwrap().not_read, 6);

    // Once they are on this computer, they are read.
    for name in &names {
        fixture.disk.download(name);
    }
    reader.look_at(&ids, &[], None).unwrap();
    reader.wait_until_idle();
    for (name, id) in names.iter().zip(&ids) {
        let properties = reader.properties(*id).unwrap().unwrap();
        assert_eq!(properties.details, DetailsState::Read, "{name}");
        assert!(properties.width.is_some(), "{name}");
    }
    assert_eq!(fixture.disk.opened().len(), 7);
    reader.shutdown();
}
