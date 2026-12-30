//! Reading zip archives: the list of entries, and the bytes of one.
//!
//! Enough of the format for what scripts meet: stored and deflated entries, UTF-8 names, and
//! the zip64 fields of archives over 4 GB or 65535 entries. Not read: encrypted entries, other
//! compression methods, archives split over several files. Nothing here writes.

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    /// Uncompressed size in bytes.
    pub size: u64,
    packed: u64,
    method: u16,
    crc: u32,
    encrypted: bool,
    /// Where the entry's local header starts.
    offset: u64,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(d: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(at..at + 8)?.try_into().ok()?))
}

const DAMAGED: &str = "the archive is damaged (its list of entries is cut off)";

/// The entries of an archive, in the order of its directory.
pub fn entries(data: &[u8]) -> Result<Vec<Entry>, String> {
    // The archive ends with a record that says where the list of entries is; only a comment
    // of up to 65535 bytes may follow it.
    let end = (0..=data.len().saturating_sub(22))
        .rev()
        .take(65536 + 1)
        .find(|&i| data[i..].starts_with(b"PK\x05\x06"))
        .ok_or("it is not a zip archive (no end record found)")?;
    let mut count = u16_at(data, end + 10).ok_or(DAMAGED)? as u64;
    let mut at = u32_at(data, end + 16).ok_or(DAMAGED)? as u64;
    if count == 0xFFFF || at == 0xFFFF_FFFF {
        // zip64: a locator in front of the end record points at the record with the real numbers
        let big = end
            .checked_sub(20)
            .filter(|&l| data[l..].starts_with(b"PK\x06\x07"))
            .and_then(|l| u64_at(data, l + 8))
            .map(|p| p as usize)
            .filter(|&p| data.get(p..).map(|d| d.starts_with(b"PK\x06\x06")).unwrap_or(false))
            .ok_or(DAMAGED)?;
        count = u64_at(data, big + 32).ok_or(DAMAGED)?;
        at = u64_at(data, big + 48).ok_or(DAMAGED)?;
    }
    let mut out = Vec::new();
    let mut p = at as usize;
    for _ in 0..count {
        if !data.get(p..).map(|d| d.starts_with(b"PK\x01\x02")).unwrap_or(false) {
            return Err(DAMAGED.to_string());
        }
        let flags = u16_at(data, p + 8).ok_or(DAMAGED)?;
        let method = u16_at(data, p + 10).ok_or(DAMAGED)?;
        let crc = u32_at(data, p + 16).ok_or(DAMAGED)?;
        let mut packed = u32_at(data, p + 20).ok_or(DAMAGED)? as u64;
        let mut size = u32_at(data, p + 24).ok_or(DAMAGED)? as u64;
        let name_len = u16_at(data, p + 28).ok_or(DAMAGED)? as usize;
        let extra_len = u16_at(data, p + 30).ok_or(DAMAGED)? as usize;
        let comment_len = u16_at(data, p + 32).ok_or(DAMAGED)? as usize;
        let mut offset = u32_at(data, p + 42).ok_or(DAMAGED)? as u64;
        let name_bytes = data.get(p + 46..p + 46 + name_len).ok_or(DAMAGED)?;
        let extra = data.get(p + 46 + name_len..p + 46 + name_len + extra_len).ok_or(DAMAGED)?;
        // zip64 extra field: the numbers that did not fit, in this order
        let mut x = 0;
        while x + 4 <= extra.len() {
            let (id, len) = (u16_at(extra, x).unwrap_or(0), u16_at(extra, x + 2).unwrap_or(0) as usize);
            if id == 1 {
                let mut q = x + 4;
                for field in [&mut size, &mut packed, &mut offset] {
                    if *field == 0xFFFF_FFFF {
                        *field = u64_at(extra, q).ok_or(DAMAGED)?;
                        q += 8;
                    }
                }
            }
            x += 4 + len;
        }
        // Names are UTF-8 in every archive written this century; an old one keeps each byte as a character.
        let name = match std::str::from_utf8(name_bytes) {
            Ok(s) => s.to_string(),
            Err(_) => name_bytes.iter().map(|b| *b as char).collect(),
        }
        .replace('\\', "/");
        out.push(Entry { is_dir: name.ends_with('/'), name, size, packed, method, crc, encrypted: flags & 1 != 0, offset });
        p += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

/// The bytes of one entry, checked against the size and checksum the archive records for it.
pub fn extract(data: &[u8], e: &Entry) -> Result<Vec<u8>, String> {
    if e.encrypted {
        return Err(format!("'{}' is encrypted (protected by a password)", e.name));
    }
    let p = e.offset as usize;
    if !data.get(p..).map(|d| d.starts_with(b"PK\x03\x04")).unwrap_or(false) {
        return Err(format!("the archive is damaged at '{}'", e.name));
    }
    let cut = || format!("the archive is cut off inside '{}'", e.name);
    let start = p + 30 + u16_at(data, p + 26).ok_or_else(cut)? as usize + u16_at(data, p + 28).ok_or_else(cut)? as usize;
    let packed = data.get(start..start + e.packed as usize).ok_or_else(cut)?;
    let bytes = match e.method {
        0 => packed.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, e.size as usize)
            .map_err(|_| format!("'{}' cannot be unpacked: its data is damaged", e.name))?,
        m => return Err(format!("'{}' is packed with a method Balm does not read (method {}; only stored and deflate)", e.name, m)),
    };
    if bytes.len() as u64 != e.size || crc32(&bytes) != e.crc {
        return Err(format!("'{}' is damaged (size or checksum differ from what the archive records)", e.name));
    }
    Ok(bytes)
}

fn crc32(bytes: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    });
    !bytes.iter().fold(!0u32, |c, b| table[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8))
}

/// Where an entry would land below a directory: its name as a relative path, or None if the
/// name would lead out of the directory (`../x`, `/x`, `C:/x`).
pub fn safe_name(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if name.starts_with('/') || parts.is_empty() || parts.iter().any(|p| *p == ".." || p.contains(':')) {
        return None;
    }
    Some(parts.join("/"))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A small archive built by hand: `stored` entries only, so no compressor is needed.
    pub fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        for (name, body) in files {
            let offset = out.len() as u32;
            let head = |sig: &[u8], out: &mut Vec<u8>| {
                out.extend_from_slice(sig);
                out.extend_from_slice(&[20, 0, 0, 8, 0, 0, 0, 0, 0, 0]); // version, flags (UTF-8), stored, time, date
                out.extend_from_slice(&crc32(body).to_le_bytes());
                out.extend_from_slice(&(body.len() as u32).to_le_bytes());
                out.extend_from_slice(&(body.len() as u32).to_le_bytes());
                out.extend_from_slice(&(name.len() as u16).to_le_bytes());
                out.extend_from_slice(&[0, 0]);
            };
            head(b"PK\x03\x04", &mut out);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(body);
            dir.extend_from_slice(b"PK\x01\x02\x14\x00");
            let mut rest = Vec::new();
            head(b"", &mut rest);
            dir.extend_from_slice(&rest);
            dir.extend_from_slice(&[0; 10]); // comment length, disk, attributes
            dir.extend_from_slice(&offset.to_le_bytes());
            dir.extend_from_slice(name.as_bytes());
        }
        let at = out.len() as u32;
        out.extend_from_slice(&dir);
        out.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn reads_what_was_stored() {
        let zip = archive(&[("a.txt", b"hello"), ("dir/", b""), ("dir/b.txt", "h\u{e9}".as_bytes())]);
        let es = entries(&zip).unwrap();
        assert_eq!(es.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a.txt", "dir/", "dir/b.txt"]);
        assert!(es[1].is_dir && !es[2].is_dir);
        assert_eq!(extract(&zip, &es[0]).unwrap(), b"hello");
        assert_eq!(extract(&zip, &es[2]).unwrap(), "h\u{e9}".as_bytes());
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(entries(b"not a zip").unwrap_err().contains("not a zip archive"));
        let mut zip = archive(&[("a.txt", b"hello")]);
        zip[30 + 5] ^= 1; // one byte of the content
        let es = entries(&zip).unwrap();
        assert!(extract(&zip, &es[0]).unwrap_err().contains("damaged"));
    }

    #[test]
    fn deflate_is_read() {
        // "aaaaaaaaaa" packed by zlib's raw deflate
        let packed = [0x4b, 0x4c, 0x84, 0x01, 0x00];
        let body = b"aaaaaaaaaa";
        let mut zip = archive(&[("a", &packed)]);
        // turn the stored entry into a deflated one of 10 bytes, in both headers
        let dir = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        for (base, method, crc, size) in [(0, 8, 14, 22), (dir, 10, 16, 24)] {
            zip[base + method] = 8;
            zip[base + crc..base + crc + 4].copy_from_slice(&crc32(body).to_le_bytes());
            zip[base + size..base + size + 4].copy_from_slice(&10u32.to_le_bytes());
        }
        let es = entries(&zip).unwrap();
        assert_eq!(extract(&zip, &es[0]).unwrap(), body);
    }

    #[test]
    fn names_that_lead_out_are_refused() {
        assert_eq!(safe_name("a/./b.txt").as_deref(), Some("a/b.txt"));
        for bad in ["../x", "a/../../x", "/etc/x", "C:/x", ""] {
            assert_eq!(safe_name(bad), None, "{}", bad);
        }
    }
}
