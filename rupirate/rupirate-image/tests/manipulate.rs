//! Manipulation integration tests: the one vocabulary against the
//! one `Image` type. They run on a plain install (no framework).
#![cfg(feature = "manipulate")]

use rupirate_image::{Format, Image, ImageError, Limits, Orientation};

/// A minimal 1x1 PNG.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xFF, 0xFF, 0x3F,
    0x00, 0x05, 0xFE, 0x02, 0xFE, 0xDC, 0xCC, 0x59, 0xE7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("rupirate-image-it-{}-{name}", std::process::id()))
}

#[test]
fn from_bytes_and_save_png() {
    let path = temp_path("it.png");
    let img = Image::from_bytes(TINY_PNG).unwrap();
    assert_eq!(img.width(), 1);
    assert_eq!(img.height(), 1);
    img.grayscale().save(&path).unwrap();
    assert!(path.exists());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_file_is_an_error() {
    assert!(matches!(
        Image::open("/tmp/no-such-image-xyz.png").unwrap_err(),
        ImageError::Unreadable { .. }
    ));
}

#[test]
fn garbage_bytes_are_an_error_not_a_panic() {
    assert!(Image::from_bytes(b"this is not an image").is_err());
    assert!(Image::from_bytes([]).is_err());
    assert!(Image::from_bytes([0x89, 0x50]).is_err());
    assert_eq!(Format::detect(b"garbage"), None);
    assert!(Image::dimensions_of(b"garbage").is_err());
    assert_eq!(Orientation::from_bytes(b"garbage"), None);
    // Every prefix of a truncated EXIF segment returns None, never a panic.
    let jpeg = Image::solid(10, 10, [1, 2, 3])
        .encode(Format::Jpeg { quality: 90 })
        .unwrap();
    for len in 0..jpeg.len() {
        assert_eq!(Orientation::from_bytes(&jpeg[..len]), None);
    }
}

#[test]
fn decompression_bomb_is_rejected_through_the_file_api_too() {
    // A PNG header claiming 16000x8000, built by the unit tests' bomb
    // builder logic: reuse the same shape here through a real file.
    let path = temp_path("bomb.png");
    let bomb = {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc: u32 = 0xFFFF_FFFF;
            for &byte in data {
                crc ^= byte as u32;
                for _ in 0..8 {
                    crc = if crc & 1 != 0 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
        fn chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let mut crc_data = kind.to_vec();
            crc_data.extend_from_slice(data);
            out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
        }
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&16_000u32.to_be_bytes());
        ihdr.extend_from_slice(&8_000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(b"IHDR", &ihdr, &mut png);
        let row = vec![0u8; 1 + 4 * 16_000];
        let mut zlib = vec![0x78, 0x01, 0x01];
        zlib.extend_from_slice(&(row.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(row.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(&row);
        zlib.extend_from_slice(&1u32.to_be_bytes());
        chunk(b"IDAT", &zlib, &mut png);
        chunk(b"IEND", &[], &mut png);
        png
    };
    assert!(bomb.len() < 100_000);
    std::fs::write(&path, &bomb).unwrap();
    assert!(matches!(
        Image::open(&path).unwrap_err(),
        ImageError::TooLarge { .. }
    ));
    assert!(matches!(
        Image::open_with_limits(
            &path,
            Limits {
                max_width: 20_000,
                max_height: 20_000,
                max_pixels: 200_000_000,
            }
        )
        .unwrap_err(),
        ImageError::Unreadable { .. }
    ));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn save_to_an_unwritable_path_is_an_error() {
    let missing_dir = temp_path("no-such-dir/out.png");
    assert!(matches!(
        Image::solid(10, 10, [1, 2, 3])
            .save(&missing_dir)
            .unwrap_err(),
        ImageError::Unwritable { .. }
    ));
}

#[test]
fn full_chain_through_files() {
    let src = temp_path("chain-src.png");
    let dst = temp_path("chain-dst.jpg");
    Image::solid(200, 100, [200, 30, 30]).save(&src).unwrap();
    let loaded = Image::open(&src)
        .unwrap()
        .cover(50, 50)
        .sepia()
        .sharpen(2.0, 0);
    loaded.save_as(&dst, Format::Jpeg { quality: 80 }).unwrap();
    let back = Image::open(&dst).unwrap();
    assert_eq!(back.dimensions(), (50, 50));
    let _ = std::fs::remove_file(&src);
    let _ = std::fs::remove_file(&dst);
}
