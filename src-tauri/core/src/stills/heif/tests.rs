//! Tests for reading what a HEIF file says about itself, on tables built
//! here and on the files kept with the tests.

use std::io::Cursor;

use super::*;

fn boxed(name: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let mut out = (contents.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(contents);
    out
}

/// A box whose contents start with a version number.
fn versioned(name: &[u8; 4], version: u8, contents: &[u8]) -> Vec<u8> {
    boxed(name, &[&[version, 0, 0, 0][..], contents].concat())
}

/// One picture, or part of one, as a file describes it.
#[derive(Clone, Copy)]
struct Picture {
    id: u16,
    kind: &'static [u8; 4],
    size: Option<(u32, u32)>,
    turns: Option<u8>,
    mirrored: bool,
}

fn picture(id: u16, kind: &'static [u8; 4], size: (u32, u32)) -> Picture {
    Picture {
        id,
        kind,
        size: Some(size),
        turns: None,
        mirrored: false,
    }
}

/// A file whose main picture is `main`. `copies` says which pictures are
/// small copies of which; `places` is the table of where things are, if
/// the file is to have one.
fn file_of(
    main: u16,
    pictures: &[Picture],
    copies: &[(u16, u16)],
    places: Option<Vec<u8>>,
) -> Vec<u8> {
    let mut list = (pictures.len() as u16).to_be_bytes().to_vec();
    for picture in pictures {
        let mut about = picture.id.to_be_bytes().to_vec();
        about.extend_from_slice(&[0, 0]);
        about.extend_from_slice(picture.kind);
        about.push(0);
        list.extend_from_slice(&versioned(b"infe", 2, &about));
    }

    let mut links = Vec::new();
    for (copy, of) in copies {
        let mut link = copy.to_be_bytes().to_vec();
        link.extend_from_slice(&1u16.to_be_bytes());
        link.extend_from_slice(&of.to_be_bytes());
        links.extend_from_slice(&boxed(b"thmb", &link));
    }

    // Everything said about any picture, in one list, and then which
    // lines of the list apply to which picture.
    let mut said = Vec::new();
    let mut lines = 0u8;
    let mut applies = (pictures.len() as u32).to_be_bytes().to_vec();
    for picture in pictures {
        let mut theirs = Vec::new();
        if let Some((width, height)) = picture.size {
            let sides = [width.to_be_bytes(), height.to_be_bytes()].concat();
            said.extend_from_slice(&versioned(b"ispe", 0, &sides));
            lines += 1;
            theirs.push(lines);
        }
        if let Some(turns) = picture.turns {
            said.extend_from_slice(&boxed(b"irot", &[turns]));
            lines += 1;
            theirs.push(lines | 0x80);
        }
        if picture.mirrored {
            said.extend_from_slice(&boxed(b"imir", &[1]));
            lines += 1;
            theirs.push(lines | 0x80);
        }
        applies.extend_from_slice(&picture.id.to_be_bytes());
        applies.push(theirs.len() as u8);
        applies.extend_from_slice(&theirs);
    }
    let about_pictures = [boxed(b"ipco", &said), versioned(b"ipma", 0, &applies)].concat();

    let mut tables = versioned(b"hdlr", 0, b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0");
    tables.extend_from_slice(&versioned(b"pitm", 0, &main.to_be_bytes()));
    if let Some(places) = places {
        tables.extend_from_slice(&places);
    }
    tables.extend_from_slice(&versioned(b"iinf", 0, &list));
    tables.extend_from_slice(&versioned(b"iref", 0, &links));
    tables.extend_from_slice(&boxed(b"iprp", &about_pictures));

    let mut file = boxed(b"ftyp", b"heic\0\0\0\0mif1heic");
    file.extend_from_slice(&versioned(b"meta", 0, &tables));
    file.extend_from_slice(&boxed(b"mdat", &[0x42; 500]));
    file
}

fn described(file: &[u8]) -> Option<Heif> {
    read(&mut Cursor::new(file), file.len() as u64).unwrap()
}

fn asset(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/stills")
        .join(name);
    std::fs::read(path).unwrap()
}

#[test]
fn a_picture_stored_whole_gives_its_size_and_its_number() {
    let file = file_of(7, &[picture(7, b"hvc1", (4032, 3024))], &[], None);

    let heif = described(&file).unwrap();

    assert_eq!((heif.width, heif.height), (4032, 3024));
    assert_eq!(heif.turns, 0);
    assert_eq!(heif.orientation(), 1);
    assert_eq!(heif.single, Some(7));
    assert!(heif.small_copies.is_empty());
    assert_eq!(heif.notes, None);
}

#[test]
fn a_picture_put_together_from_parts_has_no_number_to_ask_for() {
    // As an iPhone stores a photo: a grid of parts, each a picture.
    let file = file_of(
        3,
        &[
            picture(1, b"hvc1", (512, 512)),
            picture(2, b"hvc1", (512, 512)),
            Picture {
                turns: Some(3),
                ..picture(3, b"grid", (4032, 3024))
            },
        ],
        &[],
        None,
    );

    let heif = described(&file).unwrap();

    assert_eq!((heif.width, heif.height), (4032, 3024));
    assert_eq!(heif.single, None);
    assert_eq!(heif.turns, 3);
}

#[test]
fn turns_are_told_the_way_cameras_write_them() {
    for (turns, orientation) in [(0, 1), (1, 8), (2, 3), (3, 6)] {
        let file = file_of(
            1,
            &[Picture {
                turns: Some(turns),
                ..picture(1, b"hvc1", (4000, 3000))
            }],
            &[],
            None,
        );

        let heif = described(&file).unwrap();

        assert_eq!((heif.turns, heif.orientation()), (turns, orientation));
    }
}

#[test]
fn small_copies_of_the_same_shape_are_offered_and_the_smallest_large_enough_is_chosen() {
    // Every one turned as the photo is, unless it says otherwise.
    fn turned(id: u16, kind: &'static [u8; 4], size: (u32, u32)) -> Picture {
        Picture {
            turns: Some(1),
            ..picture(id, kind, size)
        }
    }
    let file = file_of(
        1,
        &[
            turned(1, b"hvc1", (6000, 4000)),
            // A camera's small copy, a hair off the photo's shape.
            turned(2, b"hvc1", (320, 212)),
            turned(3, b"hvc1", (1620, 1080)),
            // Square: cut from the middle, so not the photo.
            turned(4, b"hvc1", (160, 160)),
            // Not turned as the photo is.
            picture(5, b"hvc1", (480, 320)),
            // Shown as in a mirror.
            Picture {
                mirrored: true,
                ..turned(6, b"hvc1", (480, 320))
            },
            // Itself put together from parts.
            turned(7, b"grid", (960, 640)),
            // A small copy of some other picture.
            turned(8, b"hvc1", (480, 320)),
            // Says nothing of its size.
            Picture {
                size: None,
                ..turned(9, b"hvc1", (0, 0))
            },
        ],
        &[
            (2, 1),
            (3, 1),
            (4, 1),
            (5, 1),
            (6, 1),
            (7, 1),
            (8, 2),
            (9, 1),
        ],
        None,
    );

    let heif = described(&file).unwrap();

    let offered: Vec<u32> = heif.small_copies.iter().map(|copy| copy.item).collect();
    assert_eq!(offered, [2, 3]);
    assert_eq!(heif.small_copy(320).map(|copy| copy.item), Some(2));
    assert_eq!(heif.small_copy(321).map(|copy| copy.item), Some(3));
    assert_eq!(heif.small_copy(2000), None);
}

#[test]
fn a_picture_shown_as_in_a_mirror_is_left_whole_to_the_helper() {
    let file = file_of(
        1,
        &[
            Picture {
                mirrored: true,
                ..picture(1, b"hvc1", (4000, 3000))
            },
            picture(2, b"hvc1", (400, 300)),
        ],
        &[(2, 1)],
        None,
    );

    let heif = described(&file).unwrap();

    assert_eq!(heif.single, None);
    assert!(heif.small_copies.is_empty());
}

/// The table of where things are, in each of its three versions, for a
/// file whose notes are item 2, `length` bytes long at `at`.
fn places(version: u8, at: u32, length: u32, method: u16) -> Vec<u8> {
    // Places are four bytes long, lengths four, and nothing is counted
    // from anywhere but the start of the file.
    let mut table = 0x4400u16.to_be_bytes().to_vec();
    if version < 2 {
        table.extend_from_slice(&2u16.to_be_bytes());
    } else {
        table.extend_from_slice(&2u32.to_be_bytes());
    }
    for (id, at, length, method) in [(1u16, 9000, 77, 0), (2, at, length, method)] {
        if version < 2 {
            table.extend_from_slice(&id.to_be_bytes());
        } else {
            table.extend_from_slice(&u32::from(id).to_be_bytes());
        }
        if version > 0 {
            table.extend_from_slice(&method.to_be_bytes());
        }
        table.extend_from_slice(&[0, 0]);
        table.extend_from_slice(&1u16.to_be_bytes());
        table.extend_from_slice(&u32::to_be_bytes(at));
        table.extend_from_slice(&u32::to_be_bytes(length));
    }
    versioned(b"iloc", version, &table)
}

#[test]
fn the_cameras_notes_are_found_where_the_file_says_they_are() {
    let pictures = [
        picture(1, b"hvc1", (4000, 3000)),
        Picture {
            size: None,
            ..picture(2, b"Exif", (0, 0))
        },
    ];
    for version in 0..=2 {
        let file = file_of(1, &pictures, &[], Some(places(version, 1234, 567, 0)));

        let heif = described(&file).unwrap();

        assert_eq!(heif.notes, Some((1234, 567)), "version {version}");
    }

    // Notes kept inside the tables themselves are not looked for.
    let file = file_of(1, &pictures, &[], Some(places(1, 1234, 567, 1)));
    assert_eq!(described(&file).unwrap().notes, None);
}

#[test]
fn the_files_kept_with_the_tests_say_what_they_were_made_to() {
    // An iPhone's: in four parts, turned to stand upright.
    let phone = described(&asset("phone.heic")).unwrap();
    assert_eq!((phone.width, phone.height), (448, 320));
    assert_eq!((phone.turns, phone.orientation()), (3, 6));
    assert_eq!(phone.single, None);
    assert!(phone.small_copies.is_empty());
    assert!(phone.notes.is_some());

    // A camera's: stored whole, with a small copy.
    let camera = described(&asset("camera.heic")).unwrap();
    assert_eq!((camera.width, camera.height), (480, 320));
    assert_eq!((camera.turns, camera.orientation()), (1, 8));
    assert!(camera.single.is_some());
    let copy = camera.small_copy(320).expect("a small copy");
    assert_eq!((copy.width, copy.height), (320, 212));
    assert_ne!(Some(copy.item), camera.single);
    assert!(camera.notes.is_some());

    let plain = described(&asset("plain.heic")).unwrap();
    assert_eq!((plain.width, plain.height, plain.turns), (256, 192, 0));
    assert!(plain.single.is_some());
    assert_eq!(plain.notes, None);

    let avif = described(&asset("picture.avif")).unwrap();
    assert_eq!((avif.width, avif.height, avif.turns), (400, 300, 0));
    assert!(avif.single.is_some());
}

#[test]
fn files_that_say_too_little_are_left_to_the_helper() {
    // No main picture named.
    let nothing_named = file_of(9, &[picture(1, b"hvc1", (4000, 3000))], &[], None);
    // The main picture says nothing of its size.
    let no_size = file_of(
        1,
        &[Picture {
            size: None,
            ..picture(1, b"hvc1", (0, 0))
        }],
        &[],
        None,
    );
    // A video, which has no tables of this kind at all.
    let mut video = boxed(b"ftyp", b"isom\0\0\x02\0isommp41");
    video.extend_from_slice(&boxed(b"moov", &[0; 64]));

    for file in [
        &nothing_named[..],
        &no_size[..],
        &video[..],
        b"",
        b"not a picture",
    ] {
        assert_eq!(described(file), None);
    }
}

#[test]
fn tables_said_to_be_enormous_are_not_read() {
    let mut file = boxed(b"ftyp", b"heic\0\0\0\0mif1heic");
    // Nine megabytes of tables, which no photo has.
    file.extend_from_slice(&(9u32 * 1024 * 1024 + 8).to_be_bytes());
    file.extend_from_slice(b"meta");
    file.resize(file.len() + 9 * 1024 * 1024, 0);

    assert_eq!(described(&file), None);
}

/// Numbers that look random and are the same every time.
fn scrambled(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[test]
fn damaged_files_are_read_without_harm() {
    let mut seed = 0x9E37_79B9_7F4A_7C15;
    for name in ["phone.heic", "camera.heic", "plain.heic", "picture.avif"] {
        let file = asset(name);
        // The tables are in the first few kilobytes.
        let tables = file.len().min(4096);
        for _ in 0..80 {
            let length = scrambled(&mut seed) as usize % tables;
            described(&file[..length]);
        }
        for round in 0..400 {
            let mut damaged = file.clone();
            for _ in 0..1 + round % 5 {
                let at = scrambled(&mut seed) as usize % tables;
                damaged[at] = scrambled(&mut seed) as u8;
            }
            if let Some(heif) = described(&damaged) {
                assert!(heif.width > 0 && heif.height > 0 && heif.turns < 4);
            }
        }
    }
}
