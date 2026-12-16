//! Funk Lens: loading two local screenshots for the comparison view. The page
//! draws and compares them; this only reads a PNG or JPEG the user chose and
//! hands it over as a data URL.

use std::fs;
use std::path::Path;

use serde::Serialize;

/// A screenshot bigger than this is not read.
const MAX_BYTES: u64 = 48 << 20;

#[derive(Debug, Serialize)]
pub struct Shot {
    pub name: String,
    pub url: String,
    pub bytes: u64,
}

pub fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The kind of image the bytes are, by their signature, not their file name.
pub fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

pub fn load(path: &Path) -> Result<Shot, String> {
    let len = fs::metadata(path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?
        .len();
    if len > MAX_BYTES {
        return Err("Choose a screenshot under 48 MB".into());
    }
    let bytes = fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let mime = mime(&bytes).ok_or("Choose a PNG or JPEG screenshot")?;
    Ok(Shot {
        name: path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        url: format!("data:{mime};base64,{}", base64(&bytes)),
        bytes: len,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn base64_matches_the_standard_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn only_png_and_jpeg_signatures_load() {
        let tmp = TempDir::new("lens");
        let png = tmp.path().join("a.png");
        fs::write(&png, [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]).unwrap();
        let shot = load(&png).unwrap();
        assert!(shot.url.starts_with("data:image/png;base64,"));
        assert_eq!(shot.name, "a.png");
        // A renamed file is judged by its bytes.
        let fake = tmp.path().join("b.png");
        fs::write(&fake, "MZ not an image").unwrap();
        assert!(load(&fake).is_err());
        let jpg = tmp.path().join("c.jpg");
        fs::write(&jpg, [0xFF, 0xD8, 0xFF, 0xE0]).unwrap();
        assert!(load(&jpg).unwrap().url.starts_with("data:image/jpeg;"));
        assert!(load(&tmp.path().join("missing.png")).is_err());
    }
}
