//! Pictures in notes. A pasted picture is written to `images/` in the data
//! dir and the note holds `![…](bacon-image:image_….png)`; the page gets it
//! back as a data URL (it can read no file and fetch nothing itself). A
//! picture on the web is fetched only when the user asks to see it.

use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD, Engine as _};

pub const DIR: &str = "images";
const SCHEME: &str = "bacon-image:";
/// Largest picture kept or shown.
pub const MAX_BYTES: usize = 20 * 1024 * 1024;

pub fn dir() -> Result<PathBuf, String> {
    Ok(crate::config::config_dir()?.join(DIR))
}

/// What a picture is, by its first bytes: mime type and file extension.
pub fn kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some(("image/png", "png"))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("image/jpeg", "jpg"))
    } else if bytes.starts_with(b"GIF8") {
        Some(("image/gif", "gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

/// The file a `bacon-image:` address names. Only names Bacon makes are taken
/// (`image_{hex}.{ext}`), so a note's text can never point elsewhere on the disk.
pub fn file_name(url: &str) -> Option<&str> {
    let name = url.strip_prefix(SCHEME)?;
    let (stem, ext) = name.split_once('.')?;
    let id = stem.strip_prefix("image_")?;
    let ok = id.len() == 16
        && id.chars().all(|c| c.is_ascii_hexdigit())
        && matches!(ext, "png" | "jpg" | "gif" | "webp");
    ok.then_some(name)
}

pub fn data_url(bytes: &[u8]) -> Result<String, String> {
    let (mime, _) = kind(bytes).ok_or("That file is not a picture Bacon can show")?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

/// Keep a picture; returns the address the note uses for it.
pub fn save(dir: &Path, data: &str) -> Result<String, String> {
    if data.len() > MAX_BYTES / 3 * 4 + 4 {
        return Err("That picture is too large (the limit is 20 MB)".to_string());
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| "Could not read that picture".to_string())?;
    let (_, ext) = kind(&bytes).ok_or("That file is not a picture Bacon can show")?;
    let name = format!("{}.{ext}", crate::db::new_id("image"));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(dir.join(&name), &bytes))
        .map_err(|e| {
            tracing::warn!("could not keep a picture: {e}");
            "Could not save that picture".to_string()
        })?;
    Ok(format!("{SCHEME}{name}"))
}

/// The bytes of a kept picture.
pub fn read(dir: &Path, url: &str) -> Result<Vec<u8>, String> {
    let name = file_name(url).ok_or("That is not one of Bacon’s pictures")?;
    std::fs::read(dir.join(name)).map_err(|_| "This picture is missing".to_string())
}

/// For a markdown file written to `dest`: the note's pictures copied to
/// `{name}_images/` beside it, and the addresses pointing there.
pub fn beside(dir: &Path, markdown: &str, dest: &Path) -> Result<String, String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"bacon-image:image_[0-9a-fA-F]{16}\.(?:png|jpg|gif|webp)")
            .expect("static")
    });
    let stem = dest
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "note".to_string());
    let folder = format!("{stem}_images");
    let mut out = String::with_capacity(markdown.len());
    let mut last = 0;
    for m in re.find_iter(markdown) {
        let Ok(bytes) = read(dir, m.as_str()) else {
            continue;
        };
        let name = file_name(m.as_str()).ok_or("bad picture name")?;
        let to = dest.with_file_name(&folder);
        std::fs::create_dir_all(&to)
            .and_then(|()| std::fs::write(to.join(name), bytes))
            .map_err(|e| format!("Could not write the note’s pictures: {e}"))?;
        out.push_str(&markdown[last..m.start()]);
        out.push_str(&format!("{}/{name}", folder.replace(' ', "%20")));
        last = m.end();
    }
    out.push_str(&markdown[last..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];

    #[test]
    fn a_picture_is_kept_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let url = save(dir.path(), &STANDARD.encode(PNG)).unwrap();
        assert!(url.starts_with("bacon-image:") && url.ends_with(".png"));
        assert_eq!(read(dir.path(), &url).unwrap(), PNG);
        assert!(data_url(PNG).unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn only_pictures_are_kept_and_only_ours_are_read() {
        let dir = tempfile::tempdir().unwrap();
        assert!(save(dir.path(), &STANDARD.encode(b"<svg onload=x>")).is_err());
        for url in [
            "bacon-image:../config.json",
            "bacon-image:..%2Fx.png",
            "C:/x.png",
            "bacon-image:a.png",
        ] {
            assert!(read(dir.path(), url).is_err(), "{url}");
        }
    }

    #[test]
    fn a_markdown_file_takes_its_pictures_along() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let url = save(dir.path(), &STANDARD.encode(PNG)).unwrap();
        let dest = out.path().join("My note.md");
        let text = beside(dir.path(), &format!("a ![x]({url}) b"), &dest).unwrap();
        let name = file_name(&url).unwrap();
        assert_eq!(text, format!("a ![x](My%20note_images/{name}) b"));
        assert!(out.path().join("My note_images").join(name).is_file());
    }
}
