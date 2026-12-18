//! A minimal synthetic MaxMind database, built byte by byte, so
//! the driver and updater are tested against the real MMDB format
//! as parsed by the maxminddb crate. It proves format handling; it
//! does not prove MaxMind's production databases, which need a
//! license key and are covered by the ignored live tests.

fn control(out: &mut Vec<u8>, kind: u8, size: usize) {
    assert!(size < 29, "test encoder only writes small sizes");
    if kind < 8 {
        out.push((kind << 5) | size as u8);
    } else {
        out.push(size as u8);
        out.push(kind - 7);
    }
}

fn utf8(out: &mut Vec<u8>, text: &str) {
    control(out, 2, text.len());
    out.extend_from_slice(text.as_bytes());
}

fn uint16(out: &mut Vec<u8>, value: u16) {
    if value == 0 {
        control(out, 5, 0);
    } else if value <= u16::from(u8::MAX) {
        control(out, 5, 1);
        out.push(value as u8);
    } else {
        control(out, 5, 2);
        out.extend_from_slice(&value.to_be_bytes());
    }
}

fn uint32(out: &mut Vec<u8>, value: u32) {
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|b| *b != 0).unwrap_or(4);
    control(out, 6, 4 - first);
    out.extend_from_slice(&bytes[first..]);
}

fn uint64(out: &mut Vec<u8>, value: u64) {
    let bytes = value.to_be_bytes();
    let first = bytes.iter().position(|b| *b != 0).unwrap_or(8);
    control(out, 9, 8 - first);
    out.extend_from_slice(&bytes[first..]);
}

fn double(out: &mut Vec<u8>, value: f64) {
    control(out, 3, 8);
    out.extend_from_slice(&value.to_be_bytes());
}

fn boolean(out: &mut Vec<u8>, value: bool) {
    // Extended type 14; the size field carries the value.
    control(out, 14, usize::from(value));
}

fn map(out: &mut Vec<u8>, entries: usize) {
    control(out, 7, entries);
}

fn array(out: &mut Vec<u8>, entries: usize) {
    control(out, 11, entries);
}

fn names(out: &mut Vec<u8>, english: &str) {
    map(out, 1);
    utf8(out, "en");
    utf8(out, english);
}

/// A one-node IPv4 database: addresses starting with bit 0 (below
/// 128.0.0.0) resolve to a Karachi record, the rest are empty.
pub fn synthetic_mmdb(database_type: &str) -> Vec<u8> {
    // Data section: one City record.
    let mut data = Vec::new();
    map(&mut data, 6);
    utf8(&mut data, "city");
    map(&mut data, 1);
    utf8(&mut data, "names");
    names(&mut data, "Karachi");
    utf8(&mut data, "continent");
    map(&mut data, 2);
    utf8(&mut data, "code");
    utf8(&mut data, "AS");
    utf8(&mut data, "names");
    names(&mut data, "Asia");
    utf8(&mut data, "country");
    map(&mut data, 3);
    utf8(&mut data, "iso_code");
    utf8(&mut data, "PK");
    utf8(&mut data, "names");
    names(&mut data, "Pakistan");
    utf8(&mut data, "is_in_european_union");
    boolean(&mut data, false);
    utf8(&mut data, "location");
    map(&mut data, 4);
    utf8(&mut data, "latitude");
    double(&mut data, 24.8608);
    utf8(&mut data, "longitude");
    double(&mut data, 67.0011);
    utf8(&mut data, "time_zone");
    utf8(&mut data, "Asia/Karachi");
    utf8(&mut data, "accuracy_radius");
    uint16(&mut data, 50);
    utf8(&mut data, "postal");
    map(&mut data, 1);
    utf8(&mut data, "code");
    utf8(&mut data, "75500");
    utf8(&mut data, "subdivisions");
    array(&mut data, 1);
    map(&mut data, 2);
    utf8(&mut data, "iso_code");
    utf8(&mut data, "SD");
    utf8(&mut data, "names");
    names(&mut data, "Sindh");

    // Search tree: one node, 28-bit records. Left points at the
    // data record (node_count 1 + 16 separator + offset 0 = 17),
    // right is empty (node_count itself).
    // 28-bit record packing: three bytes of the left record, a
    // shared byte holding both records' top nibbles, three bytes
    // of the right record.
    let (left, right) = (17u32, 1u32);
    let mut out = Vec::new();
    out.extend_from_slice(&left.to_be_bytes()[1..4]);
    out.push((((left >> 24) & 0xf) << 4 | ((right >> 24) & 0xf)) as u8);
    out.extend_from_slice(&right.to_be_bytes()[1..4]);
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&data);

    // Metadata.
    out.extend_from_slice(b"\xab\xcd\xefMaxMind.com");
    map(&mut out, 9);
    utf8(&mut out, "binary_format_major_version");
    uint16(&mut out, 2);
    utf8(&mut out, "binary_format_minor_version");
    uint16(&mut out, 0);
    utf8(&mut out, "build_epoch");
    uint64(&mut out, 1_766_000_000);
    utf8(&mut out, "database_type");
    utf8(&mut out, database_type);
    utf8(&mut out, "description");
    names(&mut out, "Synthetic test database");
    utf8(&mut out, "ip_version");
    uint16(&mut out, 4);
    utf8(&mut out, "languages");
    array(&mut out, 1);
    utf8(&mut out, "en");
    utf8(&mut out, "node_count");
    uint32(&mut out, 1);
    utf8(&mut out, "record_size");
    uint16(&mut out, 28);
    out
}

/// A `.tar.gz` archive holding the given entries.
#[allow(dead_code)]
pub fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, path, *bytes)
            .expect("append tar entry");
    }
    let tar_bytes = builder.into_inner().expect("finish tar");
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    use std::io::Write;
    encoder.write_all(&tar_bytes).expect("gzip");
    encoder.finish().expect("finish gzip")
}

/// An archive whose database entry name traverses upward. The tar
/// builder refuses to write such a path, so the name is patched
/// into the raw header bytes (and the checksum fixed) afterwards,
/// the way a hostile archive would carry it.
#[allow(dead_code)]
pub fn tar_gz_traversal(database: &[u8]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(database.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "aa/evil.mmdb", database)
        .expect("append tar entry");
    let mut tar_bytes = builder.into_inner().expect("finish tar");
    // Header name field is the first 100 bytes; patch "aa" to ".."
    // and recompute the header checksum at offset 148.
    tar_bytes[0] = b'.';
    tar_bytes[1] = b'.';
    for byte in &mut tar_bytes[148..156] {
        *byte = b' ';
    }
    let checksum: u32 = tar_bytes[..512].iter().map(|b| u32::from(*b)).sum();
    let field = format!("{checksum:06o}\0 ");
    tar_bytes[148..156].copy_from_slice(field.as_bytes());
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    use std::io::Write;
    encoder.write_all(&tar_bytes).expect("gzip");
    encoder.finish().expect("finish gzip")
}
