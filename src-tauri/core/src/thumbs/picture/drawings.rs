//! Thumbnails of SVG drawings and of the first page of a PDF.
//!
//! Both are instructions for drawing a page, and a file someone else wrote
//! must not be able to point the reader at another file or at the network.
//! The SVG reader is told to ignore every picture link that is not the
//! drawing's own embedded bytes. The PDF reader refuses a stream that names
//! another file, and it has no network part. Neither is told the file's
//! name or where it sits. A PDF contributes its first page only. A drawing
//! has no camera date, so sorting uses the file's modified time.

use std::io::Read;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, OnceLock};

use image::{Rgb, RgbImage};

use super::{LargePictures, MakeError};

/// Embedded pictures larger than this are left out of an SVG. The shapes
/// of the drawing are still shown. The bytes are already in the file, so
/// this only stops a huge picture inside it from being opened as well.
const EMBEDDED_MOST: usize = 4 * 1024 * 1024;
/// How deep an SVG may nest. Real drawings sit well inside this, and a
/// file that nests further is refused rather than followed down.
const SVG_DEPTH: u32 = 128;

/// The computer's own fonts, loaded once. An SVG's text is set in these.
/// A font file named by the drawing is never opened: the reader has no
/// path that would do so.
fn fonts() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = resvg::usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            Arc::new(fonts)
        })
        .clone()
}

fn svg_options() -> resvg::usvg::Options<'static> {
    let resolve_data = resvg::usvg::ImageHrefResolver::default_data_resolver();
    resvg::usvg::Options {
        // No directory is given, and a link that names a file or an address
        // is ignored. A picture carried inside the drawing, as a data link,
        // is kept when it is small.
        resources_dir: None,
        default_size: resvg::usvg::Size::from_wh(320.0, 320.0).unwrap(),
        max_depth: SVG_DEPTH,
        fontdb: fonts(),
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_string: Box::new(|_href, _options| None),
            resolve_data: Box::new(move |mime, data, options| {
                if data.len() > EMBEDDED_MOST {
                    None
                } else {
                    resolve_data(mime, data, options)
                }
            }),
        },
        ..resvg::usvg::Options::default()
    }
}

/// Reads a drawing into memory, refusing one that would take more than is
/// allowed for a single picture on this computer.
fn read_for_drawing(mut file: std::fs::File, large: &LargePictures) -> Result<Vec<u8>, MakeError> {
    let length = file.metadata().map_err(MakeError::Disk)?.len();
    if length == 0 {
        return Err(MakeError::Picture("the file is empty".into()));
    }
    if length > large.most_memory() {
        return Err(MakeError::TooLarge(length));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(MakeError::from_io)?;
    if bytes.len() as u64 > large.most_memory() {
        return Err(MakeError::TooLarge(bytes.len() as u64));
    }
    Ok(bytes)
}

/// A page's long side becomes at most `side` pixels. A smaller page is not
/// enlarged. Neither side comes out shorter than one pixel.
fn scale_of(width: f32, height: f32, side: u32) -> Result<(f32, f32), MakeError> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(MakeError::Picture("the page has no size".into()));
    }
    let long = f64::from(width.max(height));
    let scale = (f64::from(side) / long).min(1.0);
    let across = (f64::from(width) * scale)
        .round()
        .clamp(1.0, f64::from(side));
    let down = (f64::from(height) * scale)
        .round()
        .clamp(1.0, f64::from(side));
    let x_scale = (across / f64::from(width)) as f32;
    let y_scale = (down / f64::from(height)) as f32;
    if x_scale <= 0.0 || y_scale <= 0.0 || !x_scale.is_finite() || !y_scale.is_finite() {
        return Err(MakeError::Picture("the page has no size".into()));
    }
    Ok((x_scale, y_scale))
}

/// Premultiplied red, green, blue and alpha, laid on white.
fn rgb_on_white(width: u32, height: u32, data: &[u8]) -> Result<RgbImage, MakeError> {
    let mut picture = RgbImage::new(width, height);
    let pixels = picture.pixels_mut();
    let (rows, _) = data.as_chunks::<4>();
    if rows.len() < pixels.len() {
        return Err(MakeError::Picture("the page could not be drawn".into()));
    }
    for (pixel, bgra) in pixels.zip(rows) {
        let alpha = u32::from(bgra[3]);
        let channel = |value: u8| u8::try_from(u32::from(value) + (255 - alpha)).unwrap_or(255);
        *pixel = Rgb([channel(bgra[0]), channel(bgra[1]), channel(bgra[2])]);
    }
    Ok(picture)
}

fn caught(work: impl FnOnce() -> Result<RgbImage, MakeError>) -> Result<RgbImage, MakeError> {
    // A damaged drawing can panic inside a reader. That is this file's
    // failure, and it must not take the thumbnail thread with it.
    match panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(result) => result,
        Err(_) => Err(MakeError::Picture("the file could not be read".into())),
    }
}

/// The drawing in `file`, fitted to `side` pixels on its long side.
pub(super) fn open_svg(
    file: std::fs::File,
    large: &LargePictures,
    side: u32,
) -> Result<RgbImage, MakeError> {
    let bytes = read_for_drawing(file, large)?;
    let needed = bytes.len() as u64;
    large.one_at_a_time(needed, || caught(|| draw_svg(&bytes, side)))
}

fn draw_svg(bytes: &[u8], side: u32) -> Result<RgbImage, MakeError> {
    let tree = resvg::usvg::Tree::from_data(bytes, &svg_options())
        .map_err(|error| MakeError::Picture(error.to_string()))?;
    let size = tree.size();
    let (x_scale, y_scale) = scale_of(size.width(), size.height(), side)?;
    let width = (f64::from(size.width()) * f64::from(x_scale)).round() as u32;
    let height = (f64::from(size.height()) * f64::from(y_scale)).round() as u32;
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(width, height) else {
        return Err(MakeError::Picture("the drawing could not be drawn".into()));
    };
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(x_scale, y_scale),
        &mut pixmap.as_mut(),
    );
    rgb_on_white(width, height, pixmap.data())
}

/// The first page of the PDF in `file`, fitted to `side` pixels on its
/// long side. Later pages are not drawn.
pub(super) fn open_pdf(
    file: std::fs::File,
    large: &LargePictures,
    side: u32,
) -> Result<RgbImage, MakeError> {
    let bytes = read_for_drawing(file, large)?;
    // One PDF at a time. A page takes longer than a photo, and two large
    // ones at once would add up.
    large.one_at_a_time(u64::MAX, || caught(|| draw_pdf(bytes, side)))
}

fn draw_pdf(bytes: Vec<u8>, side: u32) -> Result<RgbImage, MakeError> {
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).map_err(|error| {
        let message = match error {
            hayro::hayro_syntax::LoadPdfError::Decryption(_) => "this PDF is password-protected",
            hayro::hayro_syntax::LoadPdfError::Invalid => "the file could not be read as a PDF",
        };
        MakeError::Picture(message.into())
    })?;
    let Some(page) = pdf.pages().first() else {
        return Err(MakeError::Picture("the PDF has no pages".into()));
    };
    let (width, height) = page.render_dimensions();
    let (x_scale, y_scale) = scale_of(width, height, side)?;
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &hayro::hayro_interpret::InterpreterSettings::default(),
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings {
            x_scale,
            y_scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        },
    );
    let drawn_width = u32::from(pixmap.width());
    let drawn_height = u32::from(pixmap.height());
    if drawn_width == 0 || drawn_height == 0 {
        return Err(MakeError::Picture("the page could not be drawn".into()));
    }
    rgb_on_white(drawn_width, drawn_height, pixmap.data_as_u8_slice())
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Cursor;
    use std::path::Path;

    use image::{ImageFormat, RgbImage};

    use super::super::{LargePictures, MakeError, make_thumbnail};
    use crate::stills::raw::tests::{colours_of, jpeg_of, quarters};

    fn thumbnail_of(
        name: &str,
        contents: &[u8],
        large: &LargePictures,
    ) -> Result<RgbImage, MakeError> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(name);
        std::fs::write(&path, contents).unwrap();
        let jpeg = make_thumbnail(File::open(&path).unwrap(), name, None, large)?;
        assert_eq!(&jpeg[..2], [0xFF, 0xD8]);
        Ok(image::load_from_memory(&jpeg).unwrap().into_rgb8())
    }

    /// Red and green above, blue and yellow below, in SVG's own coordinates
    /// (the top of the file is the top of the picture).
    fn quarters_svg(extra: &str) -> String {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="160">
                <rect x="0" y="0" width="100" height="80" fill="#dc1414"/>
                <rect x="100" y="0" width="100" height="80" fill="#14aa14"/>
                <rect x="0" y="80" width="100" height="80" fill="#1414dc"/>
                <rect x="100" y="80" width="100" height="80" fill="#e6dc14"/>
                {extra}
            </svg>"##
        )
    }

    /// A PDF page draws from the bottom. The same four quarters, with the
    /// red at the top of the page.
    fn quarters_stream() -> &'static str {
        "1 0 0 rg\n0 80 100 80 re\nf\n0 1 0 rg\n100 80 100 80 re\nf\n0 0 1 rg\n0 0 100 80 re\nf\n1 1 0 rg\n100 0 100 80 re\nf"
    }

    fn black_stream() -> &'static str {
        "0 0 0 rg\n0 0 200 160 re\nf"
    }

    /// A PDF of these pages. Each page is a content stream, 200 by 160.
    fn pdf_of(pages: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = Vec::new();
        let mut push = |body: String| {
            offsets.push(out.len());
            let number = offsets.len();
            out.extend(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
        };
        let mut kids = String::new();
        for index in 0..pages.len() {
            kids.push_str(&format!("{} 0 R ", 3 + index * 2));
        }
        push("<< /Type /Catalog /Pages 2 0 R >>".into());
        push(format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            pages.len()
        ));
        for (index, content) in pages.iter().enumerate() {
            // Objects 1 and 2 are the catalogue and the page list. Each
            // page is then a page object and its content, so page 0's
            // content is object 4.
            let content_number = 4 + index * 2;
            push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] /Contents {content_number} 0 R >>"
            ));
            // The stream's length counts the newline that ends the data.
            push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len() + 1
            ));
        }
        let xref_at = out.len();
        let size = offsets.len() + 1;
        out.extend(format!("xref\n0 {size}\n").as_bytes());
        out.extend(b"0000000000 65535 f \n");
        for offset in offsets {
            out.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend(
            format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }

    #[test]
    fn an_svg_and_the_first_page_of_a_pdf_show_their_quarters() {
        let large = LargePictures::default();
        for (name, contents) in [
            ("drawing.svg", quarters_svg("").into_bytes()),
            ("page.pdf", pdf_of(&[quarters_stream(), black_stream()])),
            // The name does not decide the kind.
            ("page.jpg", pdf_of(&[quarters_stream()])),
            ("drawing.png", quarters_svg("").into_bytes()),
        ] {
            let thumbnail = thumbnail_of(name, &contents, &large)
                .unwrap_or_else(|error| panic!("{name}: {error:?}"));
            assert_eq!(thumbnail.dimensions(), (200, 160), "{name}");
            assert_eq!(colours_of(&thumbnail), "RGBY", "{name}");
        }
    }

    #[test]
    fn a_jpeg_named_as_a_pdf_stays_a_jpeg() {
        let jpeg = jpeg_of(&quarters(80, 60));
        let thumbnail = thumbnail_of("page.pdf", &jpeg, &LargePictures::default()).unwrap();
        assert_eq!(colours_of(&thumbnail), "RGBY");
    }

    #[test]
    fn an_svg_does_not_open_a_picture_it_links_to() {
        let folder = tempfile::tempdir().unwrap();
        let mut magenta = Vec::new();
        RgbImage::from_pixel(200, 160, image::Rgb([200, 0, 200]))
            .write_to(&mut Cursor::new(&mut magenta), ImageFormat::Png)
            .unwrap();
        let secret = folder.path().join("secret.png");
        std::fs::write(&secret, &magenta).unwrap();
        let linked = quarters_svg(&format!(
            r##"<image href="secret.png" width="200" height="160"/>
               <image href="{}" width="200" height="160"/>
               <image href="https://example.com/secret.png" width="200" height="160"/>"##,
            secret.display()
        ));
        let path = folder.path().join("drawing.svg");
        std::fs::write(&path, linked).unwrap();
        let name = "drawing.svg";
        let jpeg = make_thumbnail(
            File::open(&path).unwrap(),
            name,
            None,
            &LargePictures::default(),
        )
        .unwrap();
        let thumbnail = image::load_from_memory(&jpeg).unwrap().into_rgb8();
        assert_eq!(colours_of(&thumbnail), "RGBY");
        assert!(secret.is_file());
    }

    #[test]
    fn a_pdf_that_names_another_file_still_shows_its_page() {
        let folder = tempfile::tempdir().unwrap();
        let secret = folder.path().join("secret.bin");
        std::fs::write(&secret, [0xFF, 0x00, 0xFF]).unwrap();
        let pdf = pdf_naming(&secret);
        let thumbnail = thumbnail_of("page.pdf", &pdf, &LargePictures::default())
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(colours_of(&thumbnail), "RGBY");
    }

    /// A one-page PDF whose content is the four quarters, plus an image
    /// that claims to live in `secret` rather than in the file.
    fn pdf_naming(secret: &Path) -> Vec<u8> {
        let named = secret.display().to_string().replace('\\', "/");
        let content = format!("{}\nq\n200 0 0 160 0 0 cm\n/Im1 Do\nQ", quarters_stream());
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = Vec::new();
        let mut push = |body: String| {
            offsets.push(out.len());
            let number = offsets.len();
            out.extend(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
        };
        push("<< /Type /Catalog /Pages 2 0 R >>".into());
        push("<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into());
        push(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>"
                .into(),
        );
        push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len() + 1
        ));
        push(format!(
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /F ({named}) /Length 0 >>\nstream\nendstream"
        ));
        let xref_at = out.len();
        out.extend(b"xref\n0 6\n0000000000 65535 f \n");
        for offset in offsets {
            out.extend(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_at}\n%%EOF\n").as_bytes(),
        );
        out
    }

    #[test]
    fn a_damaged_drawing_is_refused_and_a_huge_one_is_too_large() {
        let large = LargePictures::default();
        for (name, contents) in [
            ("a.svg", &b"this is not a drawing"[..]),
            ("a.pdf", &b"%PDF-1.4\nnot a pdf"[..]),
            ("a.svg", &b""[..]),
        ] {
            let outcome = thumbnail_of(name, contents, &large);
            assert!(
                matches!(outcome, Err(MakeError::Picture(_))),
                "{name}: {outcome:?}"
            );
        }
        let pdf = pdf_of(&[quarters_stream()]);
        let tiny = LargePictures::with_limits(32, 32);
        let outcome = thumbnail_of("a.pdf", &pdf, &tiny);
        assert!(
            matches!(outcome, Err(MakeError::TooLarge(_))),
            "{outcome:?}"
        );
    }
}
