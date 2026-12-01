//! Screenshots: reading Xvfb's framebuffer and writing it as PNG.
//!
//! Xvfb started with `-fbdir` keeps each screen in a file in the X Window
//! Dump (XWD) format. Reading that file needs no X client, so the image has no
//! screenshot tool. The format is the `XWDFileHeader` of X11's `XWDFile.h`: 25
//! big-endian 32-bit fields, the window name, a colour table and the pixels.
//!
//! PNG is written with the zlib stream and the CRC-32 that `flate2` already
//! provides, as 8-bit RGB without interlacing (PNG specification, sections
//! 11.2.2 and 5.3).

use anyhow::{bail, ensure, Context, Result};

/// An RGB image, row by row, three bytes a pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgb {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 3` bytes.
    pub pixels: Vec<u8>,
}

/// A rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    /// Left edge.
    pub x: u32,
    /// Top edge.
    pub y: u32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

/// The fields of `XWDFileHeader` this reader uses, by index.
mod field {
    pub const HEADER_SIZE: usize = 0;
    pub const FILE_VERSION: usize = 1;
    pub const PIXMAP_FORMAT: usize = 2;
    pub const WIDTH: usize = 4;
    pub const HEIGHT: usize = 5;
    pub const BYTE_ORDER: usize = 7;
    pub const BITS_PER_PIXEL: usize = 11;
    pub const BYTES_PER_LINE: usize = 12;
    pub const VISUAL_CLASS: usize = 13;
    pub const RED_MASK: usize = 14;
    pub const GREEN_MASK: usize = 15;
    pub const BLUE_MASK: usize = 16;
    pub const NCOLORS: usize = 19;
    pub const COUNT: usize = 25;
}

/// The only version of the format.
const XWD_FILE_VERSION: u32 = 7;
/// `ZPixmap`: each pixel's bits together, rather than one plane at a time.
const Z_PIXMAP: u32 = 2;
/// `TrueColor` and `DirectColor`: pixels hold colour channels, not indices.
const TRUE_COLOR: u32 = 4;
const DIRECT_COLOR: u32 = 5;
/// The size of one `XWDColor` entry.
const COLOR_ENTRY: usize = 12;

/// Reads `area` of the screen in an XWD file. Pixels outside the screen are
/// not read: the area is clipped to it.
pub fn read_xwd(bytes: &[u8], area: Option<Area>) -> Result<Rgb> {
    ensure!(
        bytes.len() >= field::COUNT * 4,
        "the framebuffer file is shorter than its header"
    );
    let header: Vec<u32> = (0..field::COUNT)
        .map(|index| u32::from_be_bytes(bytes[index * 4..index * 4 + 4].try_into().unwrap()))
        .collect();
    ensure!(
        header[field::FILE_VERSION] == XWD_FILE_VERSION,
        "the framebuffer file is XWD version {}, not {XWD_FILE_VERSION}",
        header[field::FILE_VERSION]
    );
    ensure!(
        header[field::PIXMAP_FORMAT] == Z_PIXMAP,
        "the framebuffer is not a ZPixmap"
    );
    let visual = header[field::VISUAL_CLASS];
    ensure!(
        visual == TRUE_COLOR || visual == DIRECT_COLOR,
        "the framebuffer uses visual class {visual}, which has no colour channels"
    );
    let bits = header[field::BITS_PER_PIXEL];
    ensure!(
        bits == 32 || bits == 24,
        "the framebuffer has {bits} bits a pixel; only 24 and 32 are read"
    );
    let bytes_per_pixel = (bits / 8) as usize;
    let (screen_width, screen_height) = (header[field::WIDTH], header[field::HEIGHT]);
    let stride = header[field::BYTES_PER_LINE] as usize;
    let little_endian = header[field::BYTE_ORDER] == 0;
    let masks = [
        header[field::RED_MASK],
        header[field::GREEN_MASK],
        header[field::BLUE_MASK],
    ];

    let colors = header[field::NCOLORS] as usize;
    let start = (header[field::HEADER_SIZE] as usize)
        .checked_add(colors * COLOR_ENTRY)
        .context("the framebuffer header is too large")?;
    let needed = start + stride * screen_height as usize;
    ensure!(
        bytes.len() >= needed,
        "the framebuffer file has {} bytes, but its header describes {needed}",
        bytes.len()
    );
    ensure!(
        stride >= screen_width as usize * bytes_per_pixel,
        "the framebuffer's rows are shorter than its width"
    );

    let area = clip(
        area.unwrap_or(Area {
            x: 0,
            y: 0,
            width: screen_width,
            height: screen_height,
        }),
        screen_width,
        screen_height,
    );
    let Some(area) = area else {
        bail!("the area to capture lies outside the screen");
    };

    let mut pixels = Vec::with_capacity(area.width as usize * area.height as usize * 3);
    for y in area.y..area.y + area.height {
        let row = start + y as usize * stride;
        for x in area.x..area.x + area.width {
            let at = row + x as usize * bytes_per_pixel;
            let raw = &bytes[at..at + bytes_per_pixel];
            let mut value = 0u32;
            for (index, byte) in raw.iter().enumerate() {
                let shift = if little_endian {
                    index * 8
                } else {
                    (bytes_per_pixel - 1 - index) * 8
                };
                value |= u32::from(*byte) << shift;
            }
            for mask in masks {
                pixels.push(channel(value, mask));
            }
        }
    }
    Ok(Rgb {
        width: area.width,
        height: area.height,
        pixels,
    })
}

/// `area` cut to a screen of `width` by `height`, or `None` if nothing is left.
fn clip(area: Area, width: u32, height: u32) -> Option<Area> {
    let right = area.x.saturating_add(area.width).min(width);
    let bottom = area.y.saturating_add(area.height).min(height);
    (area.x < right && area.y < bottom).then(|| Area {
        x: area.x,
        y: area.y,
        width: right - area.x,
        height: bottom - area.y,
    })
}

/// The channel `mask` selects in `pixel`, scaled to eight bits.
fn channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let value = (pixel & mask) >> shift;
    if max == 0xff {
        value as u8
    } else {
        ((u64::from(value) * 255 + u64::from(max) / 2) / u64::from(max)) as u8
    }
}

/// `image` as a PNG file.
pub fn png(image: &Rgb) -> Result<Vec<u8>> {
    use std::io::Write;

    let row = image.width as usize * 3;
    ensure!(
        image.pixels.len() == row * image.height as usize,
        "the image has {} bytes, not {}",
        image.pixels.len(),
        row * image.height as usize
    );
    // Each row starts with its filter type; 0 leaves the row as it is.
    let mut raw = Vec::with_capacity((row + 1) * image.height as usize);
    for line in image.pixels.chunks(row.max(1)) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    zlib.write_all(&raw)?;
    let compressed = zlib.finish()?;

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&image.width.to_be_bytes());
    header.extend_from_slice(&image.height.to_be_bytes());
    // Bit depth 8, colour type 2 (RGB), deflate, adaptive filtering, no
    // interlace.
    header.extend_from_slice(&[8, 2, 0, 0, 0]);

    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut file, b"IHDR", &header);
    chunk(&mut file, b"IDAT", &compressed);
    chunk(&mut file, b"IEND", &[]);
    Ok(file)
}

/// Appends a chunk: its length, its type, its data and the CRC of the type
/// and the data.
fn chunk(file: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).expect("a PNG chunk is under 4 GiB");
    file.extend_from_slice(&length.to_be_bytes());
    file.extend_from_slice(kind);
    file.extend_from_slice(data);
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    file.extend_from_slice(&crc.sum().to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An XWD file of a `width` by `height` TrueColor screen at 32 bits a
    /// pixel, least significant byte first, as Xvfb writes it.
    fn xwd(width: u32, height: u32, pixel: impl Fn(u32, u32) -> u32) -> Vec<u8> {
        let name = b"Xvfb main window\0";
        let header_size = (field::COUNT * 4 + name.len()) as u32;
        let mut header = [0u32; field::COUNT];
        header[field::HEADER_SIZE] = header_size;
        header[field::FILE_VERSION] = XWD_FILE_VERSION;
        header[field::PIXMAP_FORMAT] = Z_PIXMAP;
        header[3] = 24;
        header[field::WIDTH] = width;
        header[field::HEIGHT] = height;
        header[field::BYTE_ORDER] = 0;
        header[field::BITS_PER_PIXEL] = 32;
        // Padded, as a real stride can be.
        header[field::BYTES_PER_LINE] = width * 4 + 8;
        header[field::VISUAL_CLASS] = TRUE_COLOR;
        header[field::RED_MASK] = 0xff0000;
        header[field::GREEN_MASK] = 0x00ff00;
        header[field::BLUE_MASK] = 0x0000ff;
        header[field::NCOLORS] = 2;
        let mut file: Vec<u8> = header.iter().flat_map(|v| v.to_be_bytes()).collect();
        file.extend_from_slice(name);
        file.extend(std::iter::repeat_n(0, 2 * COLOR_ENTRY));
        for y in 0..height {
            for x in 0..width {
                file.extend_from_slice(&pixel(x, y).to_le_bytes());
            }
            file.extend_from_slice(&[0xee; 8]);
        }
        file
    }

    #[test]
    fn the_pixels_are_read_through_the_masks_past_the_colour_table_and_the_padding() {
        let file = xwd(2, 2, |x, y| {
            [0x112233, 0x445566, 0x778899, 0xaabbcc][(y * 2 + x) as usize]
        });
        let image = read_xwd(&file, None).unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(
            image.pixels,
            [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc]
        );
    }

    #[test]
    fn an_area_is_cut_out_and_clipped_to_the_screen() {
        let file = xwd(4, 3, |x, y| (x << 16) | (y << 8));
        let image = read_xwd(
            &file,
            Some(Area {
                x: 2,
                y: 1,
                width: 10,
                height: 1,
            }),
        )
        .unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, [2, 1, 0, 3, 1, 0]);
        let outside = Area {
            x: 4,
            y: 0,
            width: 1,
            height: 1,
        };
        assert!(read_xwd(&file, Some(outside)).is_err());
    }

    #[test]
    fn a_truncated_file_is_an_error_rather_than_a_panic() {
        let file = xwd(3, 3, |_, _| 0);
        assert!(read_xwd(&file[..file.len() - 1], None).is_err());
        assert!(read_xwd(&file[..10], None).is_err());
    }

    #[test]
    fn narrow_channels_are_scaled_to_eight_bits() {
        assert_eq!(channel(0b11111 << 11, 0b11111 << 11), 255);
        assert_eq!(channel(0, 0b11111 << 11), 0);
        assert_eq!(channel(0x80, 0xff), 0x80);
    }

    #[test]
    fn the_png_has_its_chunks_with_correct_crcs_and_the_pixels_compressed() {
        use std::io::Read;

        let image = Rgb {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 4, 5, 6],
        };
        let file = png(&image).unwrap();
        assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
        // IEND's CRC is a constant of the format.
        assert_eq!(&file[file.len() - 12..], b"\0\0\0\0IEND\xae\x42\x60\x82");
        assert_eq!(&file[12..16], b"IHDR");
        assert_eq!(&file[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);

        let idat_length = u32::from_be_bytes(file[33..37].try_into().unwrap()) as usize;
        assert_eq!(&file[37..41], b"IDAT");
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(&file[41..41 + idat_length])
            .read_to_end(&mut raw)
            .unwrap();
        assert_eq!(raw, [0, 1, 2, 3, 4, 5, 6]);
    }
}
