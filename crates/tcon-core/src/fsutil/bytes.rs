//! Read a file as bytes for the editor's image and PDF viewers (T-101).
use std::io::Read;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Serialize;

/// Bigger files are not read (the viewer says so instead).
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileBytes {
    /// Empty when `too_large`.
    pub base64: String,
    pub size: u64,
    pub too_large: bool,
    /// Sniffed from the first bytes, else from the extension, else `application/octet-stream`.
    pub mime: String,
}

/// The MIME type of a file from its magic bytes, with the extension as a fallback.
pub fn sniff_mime(head: &[u8], path: &str) -> &'static str {
    let starts = |m: &[u8]| head.starts_with(m);
    if starts(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if starts(b"\xff\xd8\xff") {
        return "image/jpeg";
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return "image/gif";
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return "image/webp";
    }
    if starts(b"%PDF-") {
        return "application/pdf";
    }
    if starts(b"BM") && head.len() > 14 {
        return "image/bmp";
    }
    if starts(b"\x00\x00\x01\x00") {
        return "image/x-icon";
    }
    if head.len() >= 12
        && &head[4..8] == b"ftyp"
        && (&head[8..12] == b"avif" || &head[8..12] == b"avis")
    {
        return "image/avif";
    }
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Read up to `max` bytes; a bigger file comes back with `too_large` and no data.
pub fn read_bytes_sync(path: &str, max: u64) -> Result<FileBytes, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.is_dir() {
        return Err("is a folder".into());
    }
    let size = meta.len();
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if size > max {
        let mut head = [0u8; 16];
        let n = f.read(&mut head).unwrap_or(0);
        return Ok(FileBytes {
            base64: String::new(),
            size,
            too_large: true,
            mime: sniff_mime(&head[..n], path).into(),
        });
    }
    let mut buf = Vec::with_capacity(size as usize);
    f.take(max)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(FileBytes {
        mime: sniff_mime(&buf, path).into(),
        size: buf.len() as u64,
        base64: B64.encode(&buf),
        too_large: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_magic_then_extension() {
        assert_eq!(sniff_mime(b"\x89PNG\r\n\x1a\n....", "x.bin"), "image/png");
        assert_eq!(sniff_mime(b"%PDF-1.7\n", "noext"), "application/pdf");
        assert_eq!(sniff_mime(b"RIFF\0\0\0\0WEBPVP8 ", "a"), "image/webp");
        assert_eq!(sniff_mime(b"<svg", "Logo.SVG"), "image/svg+xml");
        assert_eq!(
            sniff_mime(b"\0\x01", "data.bin"),
            "application/octet-stream"
        );
    }

    #[test]
    fn reads_round_trip_and_caps_size() {
        let dir = std::env::temp_dir().join(format!("tcon-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        let data = b"\x89PNG\r\n\x1a\nrest-of-file".to_vec();
        std::fs::write(&png, &data).unwrap();
        let p = png.to_string_lossy();
        let got = read_bytes_sync(&p, MAX_BYTES).unwrap();
        assert_eq!(got.mime, "image/png");
        assert_eq!(B64.decode(&got.base64).unwrap(), data);
        let big = read_bytes_sync(&p, 4).unwrap();
        assert!(big.too_large && big.base64.is_empty());
        assert_eq!(big.mime, "image/png");
        assert_eq!(big.size, data.len() as u64);
        assert!(read_bytes_sync(&dir.to_string_lossy(), MAX_BYTES).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
