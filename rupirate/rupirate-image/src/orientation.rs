//! Minimal EXIF orientation reading: the orientation tag (0x0112) of a
//! JPEG APP1 segment or a bare TIFF file. Nothing else from EXIF is
//! parsed, and every read is bounds-checked, so truncated or
//! hostile metadata returns `None` instead of panicking.
//!
//! The `image` crate decodes pixels but never applies EXIF
//! orientation, so a phone photo stored sideways stays sideways
//! unless the caller rotates it. [`Orientation::from_bytes`] finds
//! the tag; [`Image::from_bytes_oriented`](crate::Image::from_bytes_oriented)
//! and [`Image::open_oriented`](crate::Image::open_oriented) apply
//! it.

fn read_u16(bytes: &[u8], at: usize, little_endian: bool) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(if little_endian {
        u16::from_le_bytes([pair[0], pair[1]])
    } else {
        u16::from_be_bytes([pair[0], pair[1]])
    })
}

fn read_u32(bytes: &[u8], at: usize, little_endian: bool) -> Option<u32> {
    let quad = bytes.get(at..at.checked_add(4)?)?;
    Some(if little_endian {
        u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]])
    } else {
        u32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]])
    })
}

/// The EXIF orientation tag (1-8) of a TIFF image file header, or `None`
/// when the bytes are not a TIFF header or carry no usable tag.
fn orientation_from_tiff(tiff: &[u8]) -> Option<u8> {
    let little_endian = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if read_u16(tiff, 2, little_endian)? != 42 {
        return None;
    }
    let ifd = read_u32(tiff, 4, little_endian)? as usize;
    let entries = read_u16(tiff, ifd, little_endian)? as usize;
    for index in 0..entries {
        let entry = ifd.checked_add(2)?.checked_add(index.checked_mul(12)?)?;
        if read_u16(tiff, entry, little_endian)? != 0x0112 {
            continue;
        }
        let kind = read_u16(tiff, entry + 2, little_endian)?;
        let count = read_u32(tiff, entry + 4, little_endian)?;
        if count == 0 {
            return None;
        }
        let value = match kind {
            // SHORT: the value sits in the first two bytes of the field.
            3 => read_u16(tiff, entry + 8, little_endian)? as u32,
            // LONG: the value is the whole four-byte field.
            4 => read_u32(tiff, entry + 8, little_endian)?,
            _ => return None,
        };
        return if (1..=8).contains(&value) {
            Some(value as u8)
        } else {
            None
        };
    }
    None
}

/// The EXIF orientation tag (1-8) of a JPEG file, or `None` when there
/// is no APP1 EXIF segment or no usable tag. Scanning stops at the
/// start-of-scan marker: nothing after the pixel data is metadata.
fn orientation_from_jpeg(jpeg: &[u8]) -> Option<u8> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return None;
    }
    let mut at = 2;
    while at + 4 <= jpeg.len() {
        if jpeg[at] != 0xFF {
            return None;
        }
        let marker = jpeg[at + 1];
        // Padding bytes and SOI carry no segment; SOS/EOI end the metadata.
        if marker == 0xFF || marker == 0xD8 {
            at += 1;
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let length = u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]) as usize;
        if length < 2 {
            return None;
        }
        let data_start = at + 4;
        let data_end = at.checked_add(2)?.checked_add(length)?;
        let segment = jpeg.get(data_start..data_end)?;
        if marker == 0xE1 && segment.starts_with(b"Exif\0\0") {
            return orientation_from_tiff(&segment[6..]);
        }
        at = data_end;
    }
    None
}

/// The EXIF orientation tag (1-8) of JPEG or TIFF bytes, or `None` when
/// the bytes carry no orientation. Other formats have no EXIF
/// orientation and always return `None`.
pub(crate) fn orientation_from_bytes(bytes: &[u8]) -> Option<u8> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        orientation_from_jpeg(bytes)
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        orientation_from_tiff(bytes)
    } else {
        None
    }
}

/// An EXIF orientation: how stored pixels map to the displayed
/// image. The named form of the 1-8 tag values, so call sites read
/// `Orientation::Rotate90` instead of a magic `6`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// 1: stored as displayed.
    Normal,
    /// 2: mirrored left-right.
    FlipHorizontal,
    /// 3: upside down.
    Rotate180,
    /// 4: mirrored top-bottom.
    FlipVertical,
    /// 5: transposed (mirrored and rotated 90 counter-clockwise).
    Transpose,
    /// 6: rotate 90 clockwise to display (most phone photos).
    Rotate90,
    /// 7: transverse (mirrored and rotated 90 clockwise).
    Transverse,
    /// 8: rotate 90 counter-clockwise to display.
    Rotate270,
}

impl Orientation {
    /// The orientation for an EXIF tag value, or `None` outside 1-8.
    pub fn from_exif(value: u8) -> Option<Self> {
        Some(match value {
            1 => Self::Normal,
            2 => Self::FlipHorizontal,
            3 => Self::Rotate180,
            4 => Self::FlipVertical,
            5 => Self::Transpose,
            6 => Self::Rotate90,
            7 => Self::Transverse,
            8 => Self::Rotate270,
            _ => return None,
        })
    }

    /// The EXIF tag value (1-8) for this orientation.
    pub fn to_exif(self) -> u8 {
        match self {
            Self::Normal => 1,
            Self::FlipHorizontal => 2,
            Self::Rotate180 => 3,
            Self::FlipVertical => 4,
            Self::Transpose => 5,
            Self::Rotate90 => 6,
            Self::Transverse => 7,
            Self::Rotate270 => 8,
        }
    }

    /// The orientation tag of JPEG or TIFF bytes, or `None` when the
    /// bytes carry no usable tag.
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Option<Self> {
        orientation_from_bytes(bytes.as_ref()).and_then(Self::from_exif)
    }
}

/// Build a minimal EXIF APP1 segment holding one orientation tag, for
/// tests. `little_endian` picks the TIFF byte order.
#[cfg(test)]
pub(crate) fn exif_app1(orientation: u16, little_endian: bool) -> Vec<u8> {
    let e16: fn(u16) -> [u8; 2] = if little_endian {
        u16::to_le_bytes
    } else {
        u16::to_be_bytes
    };
    let e32: fn(u32) -> [u8; 4] = if little_endian {
        u32::to_le_bytes
    } else {
        u32::to_be_bytes
    };
    let mut tiff = Vec::new();
    tiff.extend_from_slice(if little_endian { b"II" } else { b"MM" });
    tiff.extend_from_slice(&e16(42));
    tiff.extend_from_slice(&e32(8));
    tiff.extend_from_slice(&e16(1)); // one IFD entry
    tiff.extend_from_slice(&e16(0x0112));
    tiff.extend_from_slice(&e16(3)); // SHORT
    tiff.extend_from_slice(&e32(1));
    tiff.extend_from_slice(&e16(orientation));
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&e32(0)); // no next IFD
    let mut segment = b"Exif\0\0".to_vec();
    segment.extend_from_slice(&tiff);
    let mut app1 = vec![0xFF, 0xE1];
    app1.extend_from_slice(&((segment.len() + 2) as u16).to_be_bytes());
    app1.extend_from_slice(&segment);
    app1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg_with_orientation(orientation: u16, little_endian: bool) -> Vec<u8> {
        let mut jpeg = vec![0xFF, 0xD8];
        jpeg.extend_from_slice(&exif_app1(orientation, little_endian));
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        jpeg
    }

    #[test]
    fn reads_both_byte_orders() {
        assert_eq!(
            orientation_from_bytes(&jpeg_with_orientation(6, true)),
            Some(6)
        );
        assert_eq!(
            orientation_from_bytes(&jpeg_with_orientation(3, false)),
            Some(3)
        );
    }

    #[test]
    fn tiff_files_read_directly() {
        let mut plain = Vec::new();
        plain.extend_from_slice(b"II");
        plain.extend_from_slice(&42u16.to_le_bytes());
        plain.extend_from_slice(&8u32.to_le_bytes());
        plain.extend_from_slice(&1u16.to_le_bytes());
        plain.extend_from_slice(&0x0112u16.to_le_bytes());
        plain.extend_from_slice(&3u16.to_le_bytes());
        plain.extend_from_slice(&1u32.to_le_bytes());
        plain.extend_from_slice(&8u16.to_le_bytes());
        plain.extend_from_slice(&[0, 0]);
        plain.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(orientation_from_bytes(&plain), Some(8));
    }

    #[test]
    fn missing_and_bad_orientation_return_none() {
        // No EXIF at all.
        assert_eq!(orientation_from_bytes(&[0xFF, 0xD8, 0xFF, 0xD9]), None);
        // Not a JPEG or TIFF.
        assert_eq!(orientation_from_bytes(b"not an image"), None);
        // Orientation out of range.
        assert_eq!(
            orientation_from_bytes(&jpeg_with_orientation(9, true)),
            None
        );
        assert_eq!(
            orientation_from_bytes(&jpeg_with_orientation(0, true)),
            None
        );
    }

    #[test]
    fn orientation_enum_round_trips_the_tag_values() {
        for value in 1..=8u8 {
            assert_eq!(Orientation::from_exif(value).unwrap().to_exif(), value);
        }
        assert_eq!(Orientation::from_exif(0), None);
        assert_eq!(Orientation::from_exif(9), None);
        assert_eq!(
            Orientation::from_bytes(jpeg_with_orientation(6, true)),
            Some(Orientation::Rotate90)
        );
        assert_eq!(Orientation::from_bytes(b"not an image"), None);
    }

    #[test]
    fn truncated_inputs_do_not_panic() {
        let full = jpeg_with_orientation(6, true);
        for len in 0..full.len() {
            // A prefix that already holds the whole APP1 segment
            // legitimately reports 6; every other prefix reports None.
            assert!(matches!(
                orientation_from_bytes(&full[..len]),
                None | Some(6)
            ));
        }
        // Truncated TIFF header and IFD.
        for bytes in [b"II".to_vec(), b"II*\0".to_vec(), b"MM\0*".to_vec()] {
            assert_eq!(orientation_from_bytes(&bytes), None);
        }
    }
}
