//! Decoding the images pages use: PNG and ICO (such as favicons) with the
//! `image` crate, and SVG, rasterized with `resvg`.
//!
//! Images decode to premultiplied RGBA8 pixels, shared through an [`Arc`]
//! so a decoded image can be drawn from any thread without copying. An
//! SVG is rasterized once, at [`SVG_SCALE`] times its size, so it stays
//! sharp on high-density screens and when scaled up a little.

use std::fmt;
use std::sync::Arc;

/// How many pixels per CSS px SVG images are rasterized at.
pub const SVG_SCALE: f32 = 2.0;

/// A decoded image.
#[derive(Clone)]
pub struct Image {
    /// The size of the pixel data.
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA8 pixels, row by row.
    pub pixels: Arc<Vec<u8>>,
    /// The image's natural size in CSS px: its pixel size for a raster
    /// image, or its declared size for an SVG.
    pub natural_width: f32,
    pub natural_height: f32,
    /// Whether the image keeps its aspect ratio when drawn into a box of
    /// another shape, fitting inside it and centred, as an SVG does unless
    /// it says `preserveAspectRatio="none"`. Raster images stretch.
    pub keeps_aspect_ratio: bool,
}

impl Image {
    /// Where the image is drawn inside a box at `(x, y)`, `width` by
    /// `height`: the whole box, or a centred part of it if the image keeps
    /// its aspect ratio.
    pub fn fit(&self, x: f32, y: f32, width: f32, height: f32) -> (f32, f32, f32, f32) {
        if !self.keeps_aspect_ratio || self.natural_width <= 0.0 || self.natural_height <= 0.0 {
            return (x, y, width, height);
        }
        let scale = (width / self.natural_width).min(height / self.natural_height);
        let (w, h) = (self.natural_width * scale, self.natural_height * scale);
        (x + (width - w) / 2.0, y + (height - h) / 2.0, w, h)
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Image")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("natural_width", &self.natural_width)
            .field("natural_height", &self.natural_height)
            .finish_non_exhaustive()
    }
}

/// Why an image couldn't be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// A format Prism doesn't decode, such as JPEG or GIF.
    Unsupported,
    /// The data is damaged, or isn't the format it claims to be.
    Invalid(String),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported image format"),
            Self::Invalid(reason) => write!(f, "invalid image: {reason}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// The formats this crate decodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    /// A Windows icon: one or more images, of which the largest is used.
    Ico,
    Svg,
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// An icon resource's header: reserved, then type 1 (icon).
const ICO_SIGNATURE: &[u8] = b"\x00\x00\x01\x00";

/// The format of `bytes`, from their content, or else from the declared
/// MIME type `essence` (such as `image/svg+xml`).
pub fn sniff(bytes: &[u8], essence: Option<&str>) -> Option<Format> {
    if bytes.starts_with(PNG_SIGNATURE) {
        return Some(Format::Png);
    }
    if bytes.starts_with(ICO_SIGNATURE) {
        return Some(Format::Ico);
    }
    if essence.is_some_and(|e| e.eq_ignore_ascii_case("image/svg+xml")) {
        return Some(Format::Svg);
    }
    // SVG has no signature: look for its root element near the start.
    let head = &bytes[..bytes.len().min(1024)];
    let head = String::from_utf8_lossy(head);
    let trimmed = head.trim_start_matches('\u{feff}').trim_start();
    (trimmed.starts_with('<') && head.contains("<svg")).then_some(Format::Svg)
}

/// Decodes `bytes`, whose declared MIME type is `essence` if known.
pub fn decode(bytes: &[u8], essence: Option<&str>) -> Result<Image, DecodeError> {
    match sniff(bytes, essence).ok_or(DecodeError::Unsupported)? {
        Format::Png => decode_raster(bytes, image::ImageFormat::Png),
        Format::Ico => decode_raster(bytes, image::ImageFormat::Ico),
        Format::Svg => decode_svg(bytes),
    }
}

fn decode_raster(bytes: &[u8], format: image::ImageFormat) -> Result<Image, DecodeError> {
    let decoded = image::load_from_memory_with_format(bytes, format)
        .map_err(|err| DecodeError::Invalid(err.to_string()))?
        .into_rgba8();
    let (width, height) = decoded.dimensions();
    let mut pixels = decoded.into_raw();
    premultiply(&mut pixels);
    Ok(Image {
        width,
        height,
        pixels: Arc::new(pixels),
        natural_width: width as f32,
        natural_height: height as f32,
        keeps_aspect_ratio: false,
    })
}

/// Premultiplies straight-alpha RGBA8 pixels in place.
fn premultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha == 255 {
            continue;
        }
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
}

fn decode_svg(bytes: &[u8]) -> Result<Image, DecodeError> {
    let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default())
        .map_err(|err| DecodeError::Invalid(err.to_string()))?;
    let size = tree.size();
    let (natural_width, natural_height) = (size.width(), size.height());
    let width = (natural_width * SVG_SCALE).ceil().max(1.0) as u32;
    let height = (natural_height * SVG_SCALE).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| DecodeError::Invalid(format!("can't rasterize at {width}×{height}")))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(SVG_SCALE, SVG_SCALE),
        &mut pixmap.as_mut(),
    );
    // The root's preserveAspectRatio: usvg applies it within the declared
    // size, but not to the size an image is drawn at.
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    let stretches = head
        .find("<svg")
        .and_then(|start| head[start..].split_once('>'))
        .is_some_and(|(root, _)| {
            root.contains("preserveAspectRatio=\"none\"")
                || root.contains("preserveAspectRatio='none'")
        });
    // tiny-skia's pixels are premultiplied RGBA8 already.
    Ok(Image {
        width,
        height,
        pixels: Arc::new(pixmap.take()),
        natural_width,
        natural_height,
        keeps_aspect_ratio: !stretches,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×1 PNG: an opaque red pixel and a half-transparent white one.
    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let image =
            image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 255, 255, 255, 128]).unwrap();
        image
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn decodes_png_premultiplied() {
        let image = decode(&png(), None).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!((image.natural_width, image.natural_height), (2.0, 1.0));
        assert_eq!(&image.pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&image.pixels[4..], &[128, 128, 128, 128]);
    }

    #[test]
    fn decodes_svg_at_twice_its_size() {
        let svg = br##"<?xml version="1.0"?>
            <svg xmlns="http://www.w3.org/2000/svg" width="10" height="4">
              <rect width="5" height="4" fill="#00ff00"/>
            </svg>"##;
        let image = decode(svg, Some("image/svg+xml")).unwrap();
        assert_eq!((image.natural_width, image.natural_height), (10.0, 4.0));
        assert_eq!((image.width, image.height), (20, 8));
        // The left half is green, the right half transparent.
        assert_eq!(&image.pixels[..4], &[0, 255, 0, 255]);
        assert_eq!(&image.pixels[(19 * 4)..(20 * 4)], &[0, 0, 0, 0]);
        // Sniffed without a type too.
        assert!(decode(svg, None).is_ok());
        // It keeps its 10:4 shape in a box of another shape.
        assert_eq!(image.fit(0.0, 0.0, 100.0, 100.0), (0.0, 30.0, 100.0, 40.0));
        let stretchy = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="4" viewBox="0 0 10 4" preserveAspectRatio="none"/>"#;
        let stretchy = decode(stretchy, None).unwrap();
        assert_eq!(
            stretchy.fit(0.0, 0.0, 100.0, 100.0),
            (0.0, 0.0, 100.0, 100.0)
        );
    }

    /// An icon holding two images: the 2×1 PNG, and a 3×2 32-bit BMP whose
    /// pixels are all blue.
    fn ico() -> Vec<u8> {
        let png = png();
        let mut bmp = Vec::new();
        // BITMAPINFOHEADER: the height counts the image and its mask.
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&3i32.to_le_bytes());
        bmp.extend_from_slice(&4i32.to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        for _ in 0..6 {
            bmp.extend_from_slice(&[255, 0, 0, 255]);
        }
        // The AND mask: 2 rows of 3 bits, each padded to 4 bytes.
        bmp.extend_from_slice(&[0; 8]);
        let mut out = vec![0, 0, 1, 0, 2, 0];
        let mut offset = 6 + 16 * 2;
        for (width, height, bits, data) in [(2u8, 1u8, 32u16, &png), (3, 2, 32, &bmp)] {
            out.extend_from_slice(&[width, height, 0, 0]);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&bits.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(offset as u32).to_le_bytes());
            offset += data.len();
        }
        out.extend_from_slice(&png);
        out.extend_from_slice(&bmp);
        out
    }

    #[test]
    fn decodes_the_largest_image_in_an_icon() {
        let bytes = ico();
        assert_eq!(sniff(&bytes, None), Some(Format::Ico));
        let image = decode(&bytes, Some("image/x-icon")).unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!((image.natural_width, image.natural_height), (3.0, 2.0));
        assert_eq!(&image.pixels[..4], &[0, 0, 255, 255]);
        assert!(!image.keeps_aspect_ratio);
    }

    #[test]
    fn reports_unsupported_and_damaged_images() {
        assert_eq!(
            decode(b"\xff\xd8\xff\xe0 jpeg", None).unwrap_err(),
            DecodeError::Unsupported
        );
        assert!(matches!(
            decode(&png()[..20], None),
            Err(DecodeError::Invalid(_))
        ));
        assert!(matches!(
            decode(b"<svg nonsense", Some("image/svg+xml")),
            Err(DecodeError::Invalid(_))
        ));
    }
}
