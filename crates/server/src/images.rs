//! Cover pictures: decoded, turned upright, re-encoded and stored under
//! `TABIDACHI_DATA_DIR/images`, served from this origin only. Re-encoding
//! is the point for uploads: location and camera metadata never survive,
//! and nothing but JPEG, PNG and WebP is ever decoded.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use sqlx::PgPool;
use tabidachi_core::color;
use uuid::Uuid;

/// Every picture is stored at these widths (never wider than it came).
pub const WIDTHS: [u32; 3] = [640, 1280, 1920];
pub const MAX_BYTES: usize = 15 * 1024 * 1024;
const MAX_PIXELS: u64 = 40_000_000;
const QUALITY: u8 = 82;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("That is not a JPEG, PNG or WebP picture.")]
    NotAPicture,
    #[error("That picture is too large (15 MB and 40 megapixels at most).")]
    TooLarge,
    #[error("Storing the picture failed on the server.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Where a picture came from, for its credit line.
#[derive(Debug, Clone, Default)]
pub struct Credit {
    /// upload, wikimedia or pexels.
    pub source: &'static str,
    pub source_url: String,
    pub author: String,
    pub license: String,
}

pub struct Prepared {
    width: u32,
    height: u32,
    accent: [u8; 3],
    files: Vec<(u32, Vec<u8>)>,
}

/// Decode, turn upright, measure the accent, and encode every width. CPU
/// work: call from `spawn_blocking`.
pub fn prepare(bytes: &[u8]) -> Result<Prepared, ImageError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImageError::TooLarge);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| ImageError::NotAPicture)?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) {
        return Err(ImageError::NotAPicture);
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| ImageError::NotAPicture)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let orientation = decoder.orientation().map_err(|_| ImageError::NotAPicture)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| ImageError::NotAPicture)?;
    img.apply_orientation(orientation);
    let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
    let small = rgb.thumbnail(64, 64).to_rgb8();
    let accent = color::accent(small.pixels().map(|p| p.0));
    let mut files = Vec::with_capacity(WIDTHS.len());
    for want in WIDTHS {
        let scaled = if rgb.width() > want {
            rgb.resize(want, u32::MAX, image::imageops::FilterType::CatmullRom)
        } else {
            rgb.clone()
        };
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&scaled).map_err(|_| ImageError::NotAPicture)?;
        files.push((want, out));
    }
    Ok(Prepared { width: rgb.width(), height: rgb.height(), accent, files })
}

/// A small JPEG copy, at most `max` pixels wide or high: for the picker's
/// candidates, so bytes from a photo host are never served as they came.
/// CPU work: call from `spawn_blocking`.
pub fn thumbnail(bytes: &[u8], max: u32) -> Result<Vec<u8>, ImageError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImageError::TooLarge);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| ImageError::NotAPicture)?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) {
        return Err(ImageError::NotAPicture);
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|_| ImageError::NotAPicture)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(ImageError::TooLarge);
    }
    let img = DynamicImage::from_decoder(decoder).map_err(|_| ImageError::NotAPicture)?;
    let small = DynamicImage::ImageRgb8(img.thumbnail(max, max).to_rgb8());
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&small).map_err(|_| ImageError::NotAPicture)?;
    Ok(out)
}

/// At start: the pictures' folder exists and takes writes, or the server
/// says so and stops (a missing volume would otherwise surface only when
/// someone adds a photo, and fill the container's own disk if writable).
pub fn check_dir(dir: &Path) -> anyhow::Result<()> {
    let images = dir.join("images");
    let probe = images.join(".write-check");
    std::fs::create_dir_all(&images)
        .and_then(|()| std::fs::write(&probe, b"ok"))
        .and_then(|()| std::fs::remove_file(&probe))
        .map_err(|e| {
            anyhow::anyhow!(
                "{} is not writable ({e}). Mount a volume there owned by uid 1000, or set TABIDACHI_DATA_DIR.",
                dir.display()
            )
        })
}

pub fn path(dir: &Path, id: Uuid, width: u32) -> PathBuf {
    dir.join("images").join(format!("{id}-{width}.jpg"))
}

/// Prepare and store a picture for `owner`; returns its id.
pub async fn store(
    pool: &PgPool,
    dir: &Path,
    owner: Uuid,
    bytes: Vec<u8>,
    credit: &Credit,
) -> Result<Uuid, ImageError> {
    let p = tokio::task::spawn_blocking(move || prepare(&bytes))
        .await
        .map_err(|e| ImageError::Io(std::io::Error::other(e)))??;
    let id = Uuid::new_v4();
    tokio::fs::create_dir_all(dir.join("images")).await?;
    for (w, data) in &p.files {
        // Written aside, then renamed: a half-written file is never served.
        let to = path(dir, id, *w);
        let tmp = to.with_extension("part");
        tokio::fs::write(&tmp, data).await?;
        tokio::fs::rename(&tmp, &to).await?;
    }
    sqlx::query(
        "INSERT INTO images (id, owner, source, source_url, author, license, width, height, accent) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(owner)
    .bind(credit.source)
    .bind(&credit.source_url)
    .bind(&credit.author)
    .bind(&credit.license)
    .bind(p.width as i32)
    .bind(p.height as i32)
    .bind(color::hex(p.accent))
    .execute(pool)
    .await?;
    Ok(id)
}

/// Delete a picture nothing points at any more (row and files).
pub async fn collect(pool: &PgPool, dir: &Path, id: Uuid) -> Result<(), sqlx::Error> {
    let gone = sqlx::query(
        "DELETE FROM images i WHERE i.id = $1 AND NOT EXISTS (SELECT 1 FROM stops s WHERE s.cover = i.id) \
         AND NOT EXISTS (SELECT 1 FROM ideas d WHERE d.image = i.id) \
         AND NOT EXISTS (SELECT 1 FROM items t WHERE t.image = i.id) \
         AND NOT EXISTS (SELECT 1 FROM photo_picks p WHERE p.image = i.id)",
    )
    .bind(id)
    .execute(pool)
    .await?;
    if gone.rows_affected() == 1 {
        for w in WIDTHS {
            let _ = tokio::fs::remove_file(path(dir, id, w)).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, _| {
            if x < w / 4 { image::Rgb([200, 40, 30]) } else { image::Rgb([140, 150, 160]) }
        });
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img).unwrap();
        out
    }

    #[test]
    fn pictures_become_three_jpegs_with_an_accent() {
        let p = prepare(&jpeg(1600, 900)).unwrap();
        assert_eq!((p.width, p.height), (1600, 900));
        let widths: Vec<u32> = p.files.iter().map(|(_, d)| image::load_from_memory(d).unwrap().width()).collect();
        assert_eq!(widths, [640, 1280, 1600], "never wider than it came");
        assert!(p.accent[0] > p.accent[2], "the red quarter wins: {}", color::hex(p.accent));
    }

    #[test]
    fn metadata_does_not_survive() {
        // A JPEG with an EXIF segment holding a made-up GPS marker.
        let clean = jpeg(800, 600);
        let mut tagged = clean[..2].to_vec();
        let exif = b"Exif\0\0GPSLatitude 52.37 secret-camera-serial";
        tagged.extend_from_slice(&[0xFF, 0xE1]);
        tagged.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        tagged.extend_from_slice(exif);
        tagged.extend_from_slice(&clean[2..]);
        let p = prepare(&tagged).unwrap();
        for (_, d) in &p.files {
            let hay = String::from_utf8_lossy(d);
            assert!(!hay.contains("GPSLatitude") && !hay.contains("secret-camera"));
        }
    }

    #[test]
    fn only_pictures_are_decoded() {
        assert!(matches!(prepare(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), Err(ImageError::NotAPicture)));
        assert!(matches!(prepare(b"GIF89a......"), Err(ImageError::NotAPicture)));
        assert!(matches!(prepare(&vec![0u8; MAX_BYTES + 1]), Err(ImageError::TooLarge)));
    }
}
