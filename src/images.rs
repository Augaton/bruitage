// The picture of a sound: a small square PNG, images\<sound id>.png in the data folder. Whatever
// comes from outside (a site, a friend, a picked file) is decoded with limits and drawn again.
use std::fs;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits};

use crate::store;

const SIDE: u32 = 160;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "gif"];

/// Ids name files: only what an id is made of.
pub fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn path(id: &str) -> Option<PathBuf> {
    path_in(&store::data_dir(), id)
}

/// The same, in another data folder.
pub fn path_in(data: &Path, id: &str) -> Option<PathBuf> {
    is_id(id).then(|| data.join("images").join(format!("{id}.png")))
}

/// Any picture -> the square PNG, its middle kept.
pub fn thumbnail(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("image trop grosse".into());
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    // A decoder bug on a crafted picture must not take its thread down.
    let picture = catch_unwind(AssertUnwindSafe(|| reader.decode()))
        .map_err(|_| "image illisible")?
        .map_err(|_| "image illisible")?;
    // Cut to a square first: scaling an 8000 x 1 picture to cover the square would need a
    // gigabyte on the way.
    let side = picture.width().min(picture.height());
    let mut out = Cursor::new(Vec::new());
    picture
        .crop_imm(
            (picture.width() - side) / 2,
            (picture.height() - side) / 2,
            side,
            side,
        )
        .resize_exact(SIDE, SIDE, FilterType::Lanczos3)
        .to_rgba8()
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

pub fn write(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let png = thumbnail(bytes)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // Renamed into place: the window never reads half a picture.
    let tmp = file.with_extension("tmp");
    fs::write(&tmp, png).map_err(|e| e.to_string())?;
    fs::rename(&tmp, file).map_err(|e| e.to_string())
}

pub fn save(id: &str, bytes: &[u8]) -> Result<(), String> {
    write(&path(id).ok_or("identifiant invalide")?, bytes)
}

pub fn remove(id: &str) {
    if let Some(p) = path(id) {
        let _ = fs::remove_file(p);
    }
}

/// Width, height and RGBA pixels of a picture written above.
pub fn load(file: &Path) -> Option<([usize; 2], Vec<u8>)> {
    let picture = image::load_from_memory_with_format(&fs::read(file).ok()?, ImageFormat::Png)
        .ok()?
        .to_rgba8();
    Some((
        [picture.width() as usize, picture.height() as usize],
        picture.into_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_become_small_squares() {
        let mut wide = Cursor::new(Vec::new());
        image::RgbaImage::new(400, 100)
            .write_to(&mut wide, ImageFormat::Png)
            .unwrap();
        let out = thumbnail(&wide.into_inner()).unwrap();
        let back = image::load_from_memory(&out).unwrap();
        assert_eq!((back.width(), back.height()), (SIDE, SIDE));
        // A sliver must not be blown up before it is cut.
        let mut sliver = Cursor::new(Vec::new());
        image::RgbaImage::new(8000, 1)
            .write_to(&mut sliver, ImageFormat::Png)
            .unwrap();
        assert!(thumbnail(&sliver.into_inner()).is_ok());
        assert!(thumbnail(b"<html>").is_err());
        assert!(is_id("a1-b2") && !is_id("../x") && !is_id(""));
    }
}
