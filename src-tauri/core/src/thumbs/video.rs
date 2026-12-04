//! Thumbnails of videos: one frame, taken about a tenth of the way in so
//! that a black opening is not what the tile shows (v1 plan, section 8).
//! And of the kinds of still picture the same program opens: iPhone
//! photos (HEIC), AVIF, JPEG 2000 and a number of older kinds.
//!
//! The frame is fetched by a helper program that ships beside the app: a
//! small build of FFmpeg, started once for each video or picture. Two
//! things keep the helper from ever causing a download of a cloud-only
//! file:
//!
//! - It is never told where a file is. The core opens the file itself,
//!   through the one door that keeps cloud-only files shut (`disk`), and
//!   hands the helper the open file to read.
//! - The helper is built without the ability to open a file by name (see
//!   `scripts/ffmpeg/build.sh`), so it could not go looking if it tried.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use image::RgbImage;

use super::picture::{self, THUMBNAIL_SIDE};
use crate::disk;

/// The longest one video may take, however many times the helper is run.
const LIMIT: Duration = Duration::from_secs(15);
/// The frame arrives as plain pixels behind a short heading: at most this
/// many bytes for a frame of `side` pixels on its long side.
fn most_picture_bytes(side: u32) -> u64 {
    64 + u64::from(side) * u64::from(side) * 3
}
/// What the helper says about the video. Only the length is looked for.
const MOST_MESSAGE_BYTES: u64 = 256 * 1024;

/// Shrinks the frame so that its long side is at most `side` pixels, never
/// enlarging it. Some cameras store pixels that are not square ("sar" is
/// how much wider than tall each one is), so the width is corrected first.
/// Then asks for one byte for each of red, green and blue: left to
/// itself, the helper hands back two for a video or picture that holds
/// finer shades (the "HDR" videos of newer phones among them), which is
/// not what is read here.
fn shrink(side: u32) -> String {
    format!(
        "scale=\
         w='max(1,round(iw*sar*min(1,{side}/max(iw*sar,ih))))':\
         h='max(1,round(ih*min(1,{side}/max(iw*sar,ih))))',\
         format=rgb24"
    )
}

#[derive(Debug)]
pub enum VideoError {
    /// The helper program could not be started.
    Helper(io::Error),
    /// The video's file could not be read. Worth trying again another time.
    Disk(io::Error),
    /// No frame could be had from the file. Trying again would give the
    /// same answer.
    Video(String),
    /// The picture is larger than the helper was allowed to open. Only
    /// for still pictures.
    TooLarge,
}

/// A video's thumbnail and what was learned about the video on the way.
#[derive(Debug)]
pub struct VideoThumbnail {
    pub jpeg: Vec<u8>,
    /// How long the video lasts, where the helper could tell.
    pub length_ms: Option<u64>,
}

/// The helper program that opens videos.
#[derive(Debug)]
pub struct VideoHelper {
    program: PathBuf,
    limit: Duration,
    /// Set once the program has failed to start, so that it is not tried
    /// again for every video in the library.
    missing: AtomicBool,
}

/// Which picture of a file is wanted from the helper, and how it is to be
/// made small.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Still {
    /// The file's picture, made to fit a thumbnail by the helper. For
    /// every kind of picture but one put together from parts.
    Fitted,
    /// The file's main picture at exactly this size. An iPhone photo is
    /// stored as a grid of small parts, and the helper cannot work out
    /// the fit for one of those by itself.
    Main { width: u32, height: u32 },
    /// The picture the file knows by this number, as it is stored and
    /// not turned: its top left corner of `stored` pixels, which leaves
    /// out the padding some cameras add, made exactly `width` by
    /// `height`. For a picture stored whole, and for the small copy
    /// some files keep beside the main picture.
    Item {
        item: u32,
        stored: (u32, u32),
        width: u32,
        height: u32,
    },
}

/// What came of running the helper once.
struct Look {
    /// The helper said the picture is larger than it was allowed to open.
    too_large: bool,
    frame: Option<RgbImage>,
    length_ms: Option<u64>,
}

impl VideoHelper {
    /// `program` is the helper's file. Nothing is checked here: a helper
    /// that cannot be started is found out with the first video.
    pub fn new(program: impl Into<PathBuf>) -> VideoHelper {
        VideoHelper {
            program: program.into(),
            limit: LIMIT,
            missing: AtomicBool::new(false),
        }
    }

    /// For tests: a shorter limit than 15 seconds.
    #[cfg(test)]
    pub(crate) fn with_limit(mut self, limit: Duration) -> VideoHelper {
        self.limit = limit;
        self
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// False once the helper has failed to start.
    pub fn works(&self) -> bool {
        !self.missing.load(Ordering::Relaxed)
    }

    /// Makes the thumbnail of the video in `file`. `length_ms` is how long
    /// the video lasts, if that is already known.
    pub fn thumbnail(
        &self,
        file: File,
        length_ms: Option<u64>,
    ) -> Result<VideoThumbnail, VideoError> {
        match self.frame_of(&file, length_ms.filter(|length| *length > 0)) {
            Ok((frame, length_ms)) => {
                let jpeg = picture::encode_thumbnail(frame)
                    .map_err(|error| VideoError::Video(format!("{error:?}")))?;
                Ok(VideoThumbnail { jpeg, length_ms })
            }
            Err(VideoError::Helper(error)) => {
                self.missing.store(true, Ordering::Relaxed);
                Err(VideoError::Helper(error))
            }
            Err(VideoError::Video(problem)) => {
                // The helper cannot say why it gave up. If the file itself
                // cannot be read just now (a drive unplugged, say), that is
                // no fault of the video and must not be remembered as one.
                match first_byte(&file) {
                    Ok(()) => Err(VideoError::Video(problem)),
                    Err(error) => Err(VideoError::Disk(error)),
                }
            }
            Err(error) => Err(error),
        }
    }

    /// Fetches a still picture from `file`, upright and at most `side`
    /// pixels on its long side. `most_pixels` is the largest picture the
    /// helper may open.
    pub(crate) fn still(
        &self,
        file: &File,
        which: Still,
        most_pixels: u64,
        side: u32,
    ) -> Result<RgbImage, VideoError> {
        let mut before = vec![
            "-max_pixels".to_owned(),
            most_pixels.clamp(1, i32::MAX as u64).to_string(),
        ];
        let size = |width: u32, height: u32| {
            [
                "-s".to_owned(),
                format!("{width}x{height}"),
                "-pix_fmt".to_owned(),
                "rgb24".to_owned(),
            ]
        };
        let after: Vec<String> = match which {
            Still::Fitted => vec!["-vf".to_owned(), shrink(side)],
            Still::Main { width, height } => size(width, height).into(),
            Still::Item {
                item,
                stored,
                width,
                height,
            } => {
                before.push("-noautorotate".to_owned());
                vec![
                    "-map".to_owned(),
                    format!("0:#{item}"),
                    "-vf".to_owned(),
                    format!(
                        "crop=w='min(iw,{})':h='min(ih,{})':x=0:y=0,scale={width}:{height},format=rgb24",
                        stored.0, stored.1
                    ),
                ]
            }
        };
        let looked = self.run(file, &before, &after, Instant::now() + self.limit, side);
        match looked {
            Ok(Look {
                frame: Some(frame), ..
            }) => Ok(frame),
            Ok(Look { too_large, .. }) => match first_byte(file) {
                Ok(()) if too_large => Err(VideoError::TooLarge),
                Ok(()) => Err(VideoError::Video("no picture could be read".into())),
                Err(error) => Err(VideoError::Disk(error)),
            },
            Err(VideoError::Helper(error)) => {
                self.missing.store(true, Ordering::Relaxed);
                Err(VideoError::Helper(error))
            }
            Err(VideoError::Video(problem)) => match first_byte(file) {
                Ok(()) => Err(VideoError::Video(problem)),
                Err(error) => Err(VideoError::Disk(error)),
            },
            Err(error) => Err(error),
        }
    }

    fn frame_of(
        &self,
        file: &File,
        known_length_ms: Option<u64>,
    ) -> Result<(RgbImage, Option<u64>), VideoError> {
        let deadline = Instant::now() + self.limit;

        // With the length known, one run is enough: straight to a tenth of
        // the way in.
        if let Some(at_ms) = known_length_ms.map(a_tenth_of).filter(|at| *at > 0) {
            let look = self.look(file, at_ms, deadline)?;
            if let Some(frame) = look.frame {
                return Ok((frame, look.length_ms));
            }
        }

        // Otherwise the opening frame is fetched, which also tells the
        // length. It is kept in hand in case nothing better can be had:
        // some videos cannot be entered part-way.
        let first = self.look(file, 0, deadline)?;
        let later = match (known_length_ms, first.length_ms.map(a_tenth_of)) {
            (None, Some(at_ms)) if at_ms > 0 => self
                .look(file, at_ms, deadline)
                .ok()
                .and_then(|look| look.frame),
            _ => None,
        };
        match later.or(first.frame) {
            Some(frame) => Ok((frame, first.length_ms)),
            None => Err(VideoError::Video("no frame could be read".into())),
        }
    }

    /// One frame, `at_ms` into the video, at most `side` pixels on its
    /// long side. The moment is the one asked for, not merely the nearest
    /// earlier point the video can be entered at, so a frame chosen in
    /// the export window is the frame that is saved. `at_ms` of 0 is the
    /// opening frame. The length is reported when the helper could tell it.
    pub fn frame_at(
        &self,
        file: &File,
        at_ms: u64,
        side: u32,
    ) -> Result<(RgbImage, Option<u64>), VideoError> {
        let side = side.clamp(16, picture::MOST_WINDOW_SIDE);
        let deadline = Instant::now() + self.limit;
        let mut before = Vec::new();
        if at_ms > 0 {
            before.extend([
                "-ss".to_owned(),
                format!("{}.{:03}", at_ms / 1000, at_ms % 1000),
            ]);
        }
        let after = ["-vf".to_owned(), shrink(side)];
        let looked = self.run(file, &before, &after, deadline, side);
        match looked {
            Ok(Look {
                frame: Some(frame),
                length_ms,
                ..
            }) => Ok((frame, length_ms)),
            Ok(Look { too_large, .. }) => match first_byte(file) {
                Ok(()) if too_large => Err(VideoError::TooLarge),
                Ok(()) => Err(VideoError::Video("no frame could be read".into())),
                Err(error) => Err(VideoError::Disk(error)),
            },
            Err(VideoError::Helper(error)) => {
                self.missing.store(true, Ordering::Relaxed);
                Err(VideoError::Helper(error))
            }
            Err(VideoError::Video(problem)) => match first_byte(file) {
                Ok(()) => Err(VideoError::Video(problem)),
                Err(error) => Err(VideoError::Disk(error)),
            },
            Err(error) => Err(error),
        }
    }

    /// Runs the helper once, asking for the frame `at_ms` into the video.
    fn look(&self, file: &File, at_ms: u64, deadline: Instant) -> Result<Look, VideoError> {
        let mut before = Vec::new();
        if at_ms > 0 {
            // To the nearest earlier point the video can be entered at,
            // rather than playing forward from there to the exact moment.
            before.extend([
                "-ss".to_owned(),
                format!("{}.{:03}", at_ms / 1000, at_ms % 1000),
                "-noaccurate_seek".to_owned(),
            ]);
        }
        let after = ["-vf".to_owned(), shrink(THUMBNAIL_SIDE)];
        self.run(file, &before, &after, deadline, THUMBNAIL_SIDE)
    }

    /// Runs the helper once on `file`. `before` is what it is told about
    /// reading the file, and `after` about the picture to hand back,
    /// which is at most `side` pixels on its long side.
    fn run(
        &self,
        file: &File,
        before: &[String],
        after: &[String],
        deadline: Instant,
        side: u32,
    ) -> Result<Look, VideoError> {
        // The helper reads from the file's start. Its copy of the open file
        // shares one place in the file with this one, so winding this one
        // back winds back both.
        let mut input = file.try_clone().map_err(VideoError::Disk)?;
        input.seek(SeekFrom::Start(0)).map_err(VideoError::Disk)?;

        let mut command = Command::new(&self.program);
        command.args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            // Each run keeps to one processor, so the window and the
            // other thumbnails are not starved.
            "-filter_threads",
            "1",
            "-threads",
            "1",
        ]);
        command.args(before);
        // "fd:" is the file handed over as the helper's input.
        command.args(["-i", "fd:"]);
        command.args(after);
        command.args([
            "-frames:v",
            "1",
            "-an",
            "-sn",
            "-dn",
            "-f",
            "image2pipe",
            "-c:v",
            "ppm",
            "pipe:1",
        ]);
        command
            .stdin(Stdio::from(input))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        disk::forbid_downloads_in(&mut command);
        quietly(&mut command);

        let mut child = command.spawn().map_err(VideoError::Helper)?;
        let picture = child.stdout.take();
        let messages = child.stderr.take();
        let picture = thread::spawn(move || read_at_most(picture, most_picture_bytes(side)));
        let messages = thread::spawn(move || read_at_most(messages, MOST_MESSAGE_BYTES));

        let mut pause = Duration::from_millis(1);
        let finished = loop {
            match child.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_millis(8));
                }
                Ok(None) | Err(_) => break false,
            }
        };
        if !finished {
            let _ = child.kill();
            let _ = child.wait();
        }
        let picture = picture.join().unwrap_or_default();
        let messages = messages.join().unwrap_or_default();
        if !finished {
            return Err(VideoError::Video("the video took too long to open".into()));
        }
        let messages = String::from_utf8_lossy(&messages);
        Ok(Look {
            too_large: messages.contains("exceeds specified max pixel count"),
            frame: frame_in(&picture, side),
            length_ms: length_in(&messages),
        })
    }
}

fn a_tenth_of(length_ms: u64) -> u64 {
    length_ms / 10
}

/// Stops Windows opening a console window for the helper.
#[cfg(windows)]
fn quietly(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn quietly(_command: &mut Command) {}

/// Reads everything the helper writes, keeping the first `most` bytes. The
/// rest is read and dropped, so that the helper is never left waiting for
/// someone to listen.
fn read_at_most(from: Option<impl Read>, most: u64) -> Vec<u8> {
    let mut kept = Vec::new();
    if let Some(mut from) = from {
        let _ = from.by_ref().take(most).read_to_end(&mut kept);
        let _ = io::copy(&mut from, &mut io::sink());
    }
    kept
}

/// Checks that the file can still be read at all.
fn first_byte(file: &File) -> io::Result<()> {
    let mut file = file;
    file.seek(SeekFrom::Start(0))?;
    file.read(&mut [0u8; 1]).map(|_| ())
}

/// The frame the helper wrote, if it wrote a whole one. It comes as "PPM":
/// the words `P6`, width, height and `255`, then three bytes for each
/// pixel.
fn frame_in(bytes: &[u8], side: u32) -> Option<RgbImage> {
    let mut at = 0;
    let mut word = || {
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let word = std::str::from_utf8(&bytes[start..at]).ok()?;
        // One blank follows each word.
        at += 1;
        Some(word)
    };
    if word()? != "P6" {
        return None;
    }
    let width: u32 = word()?.parse().ok()?;
    let height: u32 = word()?.parse().ok()?;
    if word()? != "255" {
        return None;
    }
    if width == 0 || height == 0 || width > side || height > side {
        return None;
    }
    let length = width as usize * height as usize * 3;
    let pixels = bytes.get(at..at + length)?;
    RgbImage::from_raw(width, height, pixels.to_vec())
}

/// The video's length, from the line in which the helper describes what it
/// opened: `Duration: 00:01:23.45, start: 0.000000, bitrate: 2000 kb/s`.
fn length_in(messages: &str) -> Option<u64> {
    let line = messages
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("Duration: "))?;
    let mut parts = line.split(',').next()?.trim().split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let minutes: u64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let length_ms = (hours * 3600 + minutes * 60) * 1000 + (seconds * 1000.0).round() as u64;
    (length_ms > 0).then_some(length_ms)
}

/// The helper that tests and speed measurements run against on a
/// developer's computer and on the build machines: the file named by
/// `LIGHTFOLDER_FFMPEG`, or else the one `scripts/ffmpeg/build.sh` leaves
/// in `src-tauri/binaries`. The installed app does not use this; it looks
/// beside its own program.
///
/// Without either, the answer is `None` and the caller skips what needs
/// the helper, except on the build machines (where `CI` is set), which
/// must always have it.
#[doc(hidden)]
pub fn development_helper() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("LIGHTFOLDER_FFMPEG") {
        let named = PathBuf::from(named);
        assert!(
            named.is_file(),
            "LIGHTFOLDER_FFMPEG names {}, which is not there",
            named.display()
        );
        return Some(named);
    }
    let name = if cfg!(windows) {
        "lightfolder-ffmpeg-x86_64-pc-windows-msvc.exe".to_owned()
    } else if cfg!(target_os = "macos") {
        "lightfolder-ffmpeg-universal-apple-darwin".to_owned()
    } else {
        format!(
            "lightfolder-ffmpeg-{}-unknown-linux-gnu",
            std::env::consts::ARCH
        )
    };
    let built = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../binaries")
        .join(name);
    if built.is_file() {
        return Some(built);
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "the video helper is missing at {}; build it with scripts/ffmpeg/build.sh",
        built.display()
    );
    eprintln!("skipped: the video helper is not built (scripts/ffmpeg/build.sh builds it)");
    None
}

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;

    use super::VideoHelper;

    pub(crate) fn helper_program() -> Option<PathBuf> {
        super::development_helper()
    }

    pub(crate) fn helper() -> Option<VideoHelper> {
        helper_program().map(VideoHelper::new)
    }

    /// One of the short videos kept with the tests.
    pub(crate) fn clip(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/videos")
            .join(name)
    }
}

#[cfg(test)]
mod tests {
    use image::Rgb;

    use super::testing::{clip, helper};
    use super::*;

    fn thumbnail_of(name: &str, length_ms: Option<u64>) -> Option<(RgbImage, Option<u64>)> {
        let helper = helper()?;
        let made = helper
            .thumbnail(File::open(clip(name)).unwrap(), length_ms)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert_eq!(
            &made.jpeg[..2],
            [0xFF, 0xD8],
            "a thumbnail is always a JPEG"
        );
        Some((
            image::load_from_memory(&made.jpeg).unwrap().into_rgb8(),
            made.length_ms,
        ))
    }

    fn is_red(pixel: &Rgb<u8>) -> bool {
        pixel[0] > 140 && pixel[1] < 110 && pixel[2] < 110
    }

    fn is_blue(pixel: &Rgb<u8>) -> bool {
        pixel[2] > 140 && pixel[0] < 110 && pixel[1] < 110
    }

    /// Every clip is ten seconds long: black for the first half second,
    /// then red on the left and blue on the right.
    fn assert_red_and_blue(name: &str, frame: &RgbImage) {
        let (width, height) = frame.dimensions();
        let left = frame.get_pixel(width / 4, height / 2);
        let right = frame.get_pixel(width * 3 / 4, height / 2);
        assert!(is_red(left), "{name}: the left is {left:?}, not red");
        assert!(is_blue(right), "{name}: the right is {right:?}, not blue");
    }

    fn assert_about_ten_seconds(name: &str, length_ms: Option<u64>) {
        let length_ms = length_ms.unwrap_or_else(|| panic!("{name}: no length was found"));
        assert!(
            (9_500..=10_500).contains(&length_ms),
            "{name}: {length_ms} ms"
        );
    }

    #[test]
    fn every_kind_of_video_the_plan_lists_gives_a_frame_from_after_the_black_opening() {
        for (name, size) in [
            ("phone.mp4", (320, 240)),
            ("phone-hevc.mov", (320, 240)),
            // As newer phones record: ten bits for each colour.
            ("phone-hdr.mov", (320, 240)),
            ("old-camera.avi", (320, 240)),
            ("camera-mjpeg.avi", (320, 240)),
            ("windows.wmv", (320, 240)),
            ("camcorder.mpg", (320, 240)),
            ("camcorder.mts", (320, 240)),
            ("web.webm", (320, 240)),
            ("web.mkv", (320, 240)),
            // Old phones filmed at 176 by 144, which is not enlarged.
            ("old-phone.3gp", (176, 144)),
            // Kinds added later: the newest web video (AV1), and older
            // ones from the web, from DVDs and from downloads.
            ("newest-web.mp4", (320, 240)),
            ("flash.flv", (320, 240)),
            ("old-web.ogv", (320, 240)),
            ("real.rm", (320, 240)),
            ("dvd.vob", (320, 240)),
            ("old-download.divx", (320, 240)),
        ] {
            let Some((frame, length_ms)) = thumbnail_of(name, None) else {
                return;
            };
            assert_eq!(frame.dimensions(), size, "{name}");
            assert_red_and_blue(name, &frame);
            assert_about_ten_seconds(name, length_ms);
        }
    }

    #[test]
    fn a_chosen_moment_is_that_frame_and_the_opening_is_earlier() {
        let Some(helper) = helper() else {
            return;
        };
        let file = File::open(clip("phone.mp4")).unwrap();
        let (opening, length_ms) = helper.frame_at(&file, 0, 320).unwrap();
        assert_about_ten_seconds("phone.mp4", length_ms);
        let left = opening.get_pixel(opening.width() / 4, opening.height() / 2);
        assert!(
            !is_red(left),
            "the opening frame is already the later picture: {left:?}"
        );
        let (later, _) = helper.frame_at(&file, 2_000, 320).unwrap();
        assert_red_and_blue("phone.mp4", &later);
        assert_ne!(
            opening.get_pixel(opening.width() / 4, opening.height() / 2),
            later.get_pixel(later.width() / 4, later.height() / 2)
        );
    }

    #[test]
    fn a_length_known_beforehand_is_used() {
        // Told the right length, the helper goes straight to a tenth of
        // the way in, which is past the black opening.
        let Some((frame, _)) = thumbnail_of("phone.mp4", Some(10_000)) else {
            return;
        };
        assert_red_and_blue("phone.mp4", &frame);

        // Told a length far too long, it looks past the video's end, finds
        // nothing, and falls back on the opening frame rather than failing.
        let (frame, length_ms) = thumbnail_of("phone.mp4", Some(3_600_000)).unwrap();
        assert_eq!(frame.dimensions(), (320, 240));
        assert_about_ten_seconds("phone.mp4", length_ms);
    }

    #[test]
    fn a_video_filmed_with_the_phone_upright_comes_out_upright() {
        // Stored lying down, with a note to turn it a quarter turn: red
        // ends up at the top.
        let Some((frame, _)) = thumbnail_of("phone-upright.mp4", None) else {
            return;
        };
        assert_eq!(frame.dimensions(), (240, 320));
        let top = frame.get_pixel(120, 80);
        let bottom = frame.get_pixel(120, 240);
        assert!(is_red(top), "the top is {top:?}, not red");
        assert!(is_blue(bottom), "the bottom is {bottom:?}, not blue");
    }

    #[test]
    fn a_small_video_is_not_enlarged_and_a_wide_one_keeps_its_shape() {
        let Some((frame, _)) = thumbnail_of("small.mp4", None) else {
            return;
        };
        assert_eq!(frame.dimensions(), (160, 120));

        // 720 by 480 stored pixels shown at 16:9, as DVD camcorders do.
        let (frame, _) = thumbnail_of("widescreen.mpg", None).unwrap();
        assert_eq!(frame.dimensions(), (320, 180));
        assert_red_and_blue("widescreen.mpg", &frame);
    }

    #[test]
    fn files_that_are_not_videos_are_refused_for_good() {
        let Some(helper) = helper() else {
            return;
        };
        let folder = tempfile::tempdir().unwrap();
        let whole = std::fs::read(clip("phone.mp4")).unwrap();
        for (name, contents) in [
            ("words.mp4", b"this is not a video".as_slice()),
            ("empty.mp4", b"".as_slice()),
            ("cut-short.mp4", &whole[..600]),
        ] {
            let path = folder.path().join(name);
            std::fs::write(&path, contents).unwrap();
            let outcome = helper.thumbnail(File::open(&path).unwrap(), None);
            assert!(
                matches!(outcome, Err(VideoError::Video(_))),
                "{name} gave {outcome:?}"
            );
        }
        assert!(helper.works());
    }

    #[test]
    fn a_helper_that_is_not_there_is_found_out_once() {
        let folder = tempfile::tempdir().unwrap();
        let helper = VideoHelper::new(folder.path().join("no-such-program"));
        assert!(helper.works());

        let outcome = helper.thumbnail(File::open(clip("phone.mp4")).unwrap(), None);

        assert!(matches!(outcome, Err(VideoError::Helper(_))), "{outcome:?}");
        assert!(!helper.works());
    }

    /// A helper that never finishes is stopped at the limit.
    #[cfg(unix)]
    #[test]
    fn a_video_that_takes_too_long_is_given_up_on() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("slow-helper");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let helper = VideoHelper::new(&program).with_limit(Duration::from_millis(300));

        let started = Instant::now();
        let outcome = helper.thumbnail(File::open(clip("phone.mp4")).unwrap(), None);

        assert!(matches!(outcome, Err(VideoError::Video(_))), "{outcome:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(helper.works(), "slow is not the same as missing");
    }

    #[test]
    fn the_helper_cannot_open_a_file_by_name() {
        // The second lock on cloud-only files: even asked outright, the
        // helper opens nothing but what it is handed.
        let Some(helper) = helper() else {
            return;
        };
        let output = Command::new(helper.program())
            .args(["-nostdin", "-hide_banner", "-i"])
            .arg(clip("phone.mp4"))
            .args([
                "-frames:v",
                "1",
                "-f",
                "image2pipe",
                "-c:v",
                "ppm",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .output()
            .unwrap();

        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("Protocol not found"), "{said}");
    }

    #[test]
    fn the_frame_and_the_length_are_read_from_what_the_helper_writes() {
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
        let frame = frame_in(&ppm, THUMBNAIL_SIDE).unwrap();
        assert_eq!(frame.dimensions(), (2, 1));
        assert_eq!(frame.get_pixel(1, 0), &Rgb([0, 0, 255]));

        // Cut short, not a frame at all, and far larger than was asked for.
        assert!(frame_in(&ppm[..ppm.len() - 1], THUMBNAIL_SIDE).is_none());
        assert!(frame_in(b"", THUMBNAIL_SIDE).is_none());
        assert!(frame_in(b"P5\n2 1\n255\n\0\0", THUMBNAIL_SIDE).is_none());
        assert!(frame_in(b"P6\n5000 5000\n255\n", THUMBNAIL_SIDE).is_none());

        let said = "Input #0, avi, from 'fd:':\n  Metadata:\n    title           : Duration: 99:00:00.00\n  Duration: 01:02:03.45, start: 0.000000, bitrate: 2000 kb/s\n";
        assert_eq!(length_in(said), Some(3_723_450));
        assert_eq!(length_in("  Duration: N/A, bitrate: N/A\n"), None);
        assert_eq!(length_in("  Duration: 00:00:00.00, start: 0\n"), None);
        assert_eq!(length_in("nothing of the kind"), None);
    }
}
