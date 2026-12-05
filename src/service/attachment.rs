//! Preparing, storing and loading copilot image attachments. See [crate::model::attachment].
//!
//! CONTRACT: signatures are fixed (other modules call them).

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::{DynamicImage, ExtendedColorType, ImageFormat, ImageReader, Limits};

use crate::i18n::tr;
use crate::model::attachment::{Attachment, AttachmentRef, MAX_BYTES, MAX_READ_BYTES, MAX_SIDE_PX};
use crate::model::encoding::sha256_hex;
use crate::service::annotation::ingest;

/// A picture with a side past this is refused before it is decoded (memory).
const MAX_SOURCE_SIDE: u32 = 16_384;
/// JPEG quality of a re-encoded picture.
const JPEG_QUALITY: u8 = 85;

/// Why an image was refused, worded for the user.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AttachError {
    #[error("{0}")]
    Refused(String),
}

fn refuse(text: &str) -> AttachError {
    AttachError::Refused(text.to_string())
}

/// Turns raw bytes (a file, a clipboard picture) into an image ready to send: checks the type,
/// decodes, scales the long side down to MAX_SIDE_PX, re-encodes (PNG stays PNG, others JPEG),
/// checks MAX_BYTES, and names it by the SHA-256 of the prepared bytes. Pure: no disk, no UI.
pub fn prepare(bytes: &[u8], name: &str) -> Result<Attachment, AttachError> {
    if bytes.is_empty() {
        return Err(refuse(tr!("That file is empty.")));
    }
    if bytes.len() > MAX_READ_BYTES {
        return Err(refuse(tr!(
            "That picture is over 20 MB. Choose a smaller one."
        )));
    }
    // Only PNG and JPEG can be decoded here; WebP and GIF are not built in.
    let format = ingest::sniff(bytes).ok_or_else(|| refuse(tr!("Use PNG or JPEG.")))?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    reader.limits(limits);
    let mut image = reader.decode().map_err(|error| match error {
        image::ImageError::Limits(_) => refuse(tr!("That picture is too large.")),
        _ => refuse(tr!("That picture could not be read.")),
    })?;
    if image.width() == 0 || image.height() == 0 {
        return Err(refuse(tr!("That picture could not be read.")));
    }
    if image.width().max(image.height()) > MAX_SIDE_PX {
        image = image.resize(
            MAX_SIDE_PX,
            MAX_SIDE_PX,
            image::imageops::FilterType::Lanczos3,
        );
    }
    let (mut encoded, mut media_type) = if format == ImageFormat::Png {
        (encode_png(&image)?, "image/png")
    } else {
        (encode_jpeg(&image)?, "image/jpeg")
    };
    if encoded.len() > MAX_BYTES && media_type == "image/png" {
        encoded = encode_jpeg(&image)?;
        media_type = "image/jpeg";
    }
    if encoded.len() > MAX_BYTES {
        return Err(refuse(tr!(
            "That picture is still over 5 MB after shrinking."
        )));
    }
    let name = name.trim();
    Ok(Attachment {
        meta: AttachmentRef {
            id: sha256_hex(&encoded),
            media_type: media_type.to_string(),
            name: if name.is_empty() {
                "Pasted image".to_string()
            } else {
                name.to_string()
            },
            width: image.width(),
            height: image.height(),
        },
        bytes: Arc::from(encoded),
    })
}

fn encode_png(image: &DynamicImage) -> Result<Vec<u8>, AttachError> {
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|_| refuse(tr!("That picture could not be read.")))?;
    Ok(out)
}

fn encode_jpeg(image: &DynamicImage) -> Result<Vec<u8>, AttachError> {
    let rgb = image.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|_| refuse(tr!("That picture could not be read.")))?;
    Ok(out)
}

/// Where attachment files live: `<data_dir>/attachments`. None when there is no data dir.
pub fn dir() -> Option<PathBuf> {
    Some(crate::paths::data_dir()?.join("attachments"))
}

/// An id is 64 lower-case hex digits; anything else never names a file here.
fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid(text: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, text.to_string())
}

fn file_path(dir: &Path, reference: &AttachmentRef) -> PathBuf {
    dir.join(format!("{}.{}", reference.id, reference.extension()))
}

/// Writes the image as `<dir>/<id>.<ext>` unless that file is already there. Creates `dir`.
pub fn store(dir: &Path, attachment: &Attachment) -> std::io::Result<()> {
    if !valid_id(&attachment.meta.id) {
        return Err(invalid("bad attachment id"));
    }
    std::fs::create_dir_all(dir)?;
    let path = file_path(dir, &attachment.meta);
    if path.exists() {
        return Ok(());
    }
    // Written beside the name first, so a crash never leaves half a picture under it.
    let temp = dir.join(format!("{}.tmp", attachment.meta.id));
    std::fs::write(&temp, &attachment.bytes[..])?;
    std::fs::rename(&temp, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

/// Reads a stored image back. An error when the file is gone or its hash does not match.
pub fn load(dir: &Path, reference: &AttachmentRef) -> std::io::Result<Attachment> {
    if !valid_id(&reference.id) {
        return Err(invalid("bad attachment id"));
    }
    let bytes = std::fs::read(file_path(dir, reference))?;
    if sha256_hex(&bytes) != reference.id {
        return Err(invalid("attachment file does not match its hash"));
    }
    Ok(Attachment {
        meta: reference.clone(),
        bytes: Arc::from(bytes),
    })
}

/// Deletes files in `dir` whose id is not in `used`. Returns how many were deleted.
/// Not called yet: deleting unused files when chats are deleted is a later step.
#[cfg_attr(not(test), allow(dead_code))]
pub fn sweep(dir: &Path, used: &HashSet<String>) -> std::io::Result<usize> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut deleted = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        // Only files this module wrote: a hash name. Anything else is not ours to delete.
        if !path.is_file() || !valid_id(stem) || used.contains(stem) {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            deleted += 1;
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        DynamicImage::new_rgba8(width, height)
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .unwrap();
        out
    }

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        encode_jpeg(&DynamicImage::new_rgb8(width, height)).unwrap()
    }

    fn temp_dir() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "degenview-attach-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_big_picture_is_scaled_to_the_long_side_limit() {
        let attachment = prepare(&png(4000, 3000), "big.png").unwrap();
        assert_eq!(attachment.meta.width, MAX_SIDE_PX);
        assert_eq!(attachment.meta.height, 1176);
        let (_, width, height) = ingest::describe(&attachment.bytes).unwrap();
        assert_eq!((width, height), (MAX_SIDE_PX, 1176));
    }

    #[test]
    fn a_small_picture_keeps_its_size() {
        let attachment = prepare(&png(40, 30), "small.png").unwrap();
        assert_eq!((attachment.meta.width, attachment.meta.height), (40, 30));
    }

    #[test]
    fn a_png_stays_a_png() {
        let attachment = prepare(&png(100, 100), "a.png").unwrap();
        assert_eq!(attachment.meta.media_type, "image/png");
        assert_eq!(ingest::sniff(&attachment.bytes), Some(ImageFormat::Png));
    }

    #[test]
    fn a_jpeg_stays_a_jpeg() {
        let attachment = prepare(&jpeg(100, 80), "a.jpg").unwrap();
        assert_eq!(attachment.meta.media_type, "image/jpeg");
        assert_eq!(ingest::sniff(&attachment.bytes), Some(ImageFormat::Jpeg));
    }

    #[test]
    fn the_id_is_the_hash_of_the_prepared_bytes() {
        let attachment = prepare(&png(10, 10), "a.png").unwrap();
        assert_eq!(attachment.meta.id, sha256_hex(&attachment.bytes));
    }

    #[test]
    fn a_name_left_empty_becomes_pasted_image() {
        assert_eq!(
            prepare(&png(10, 10), " ").unwrap().meta.name,
            "Pasted image"
        );
    }

    #[test]
    fn garbage_and_other_formats_are_refused() {
        assert!(prepare(b"not a picture at all", "x").is_err());
        assert!(prepare(&[], "x").is_err());
        assert!(prepare(b"GIF89a....", "x").is_err());
        let truncated = &png(50, 50)[..40];
        assert!(prepare(truncated, "x").is_err());
    }

    #[test]
    fn a_stored_picture_loads_back_the_same() {
        let dir = temp_dir();
        let attachment = prepare(&png(30, 20), "a.png").unwrap();
        store(&dir, &attachment).unwrap();
        store(&dir, &attachment).unwrap();
        let loaded = load(&dir, &attachment.meta).unwrap();
        assert_eq!(loaded, attachment);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_changed_file_is_not_loaded() {
        let dir = temp_dir();
        let attachment = prepare(&png(30, 20), "a.png").unwrap();
        store(&dir, &attachment).unwrap();
        std::fs::write(file_path(&dir, &attachment.meta), b"changed").unwrap();
        let error = load(&dir, &attachment.meta).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_is_an_error_and_a_bad_id_never_reads_a_path() {
        let dir = temp_dir();
        let mut meta = prepare(&png(30, 20), "a.png").unwrap().meta;
        assert!(load(&dir, &meta).is_err());
        meta.id = "../secret".to_string();
        assert!(load(&dir, &meta).is_err());
    }

    #[test]
    fn sweep_deletes_only_what_is_unused() {
        let dir = temp_dir();
        let keep = prepare(&png(30, 20), "keep.png").unwrap();
        let drop = prepare(&png(31, 20), "drop.png").unwrap();
        store(&dir, &keep).unwrap();
        store(&dir, &drop).unwrap();
        std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
        let used = HashSet::from([keep.meta.id.clone()]);
        assert_eq!(sweep(&dir, &used).unwrap(), 1);
        assert!(load(&dir, &keep.meta).is_ok());
        assert!(load(&dir, &drop.meta).is_err());
        assert!(dir.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweeping_a_missing_folder_deletes_nothing() {
        assert_eq!(sweep(&temp_dir(), &HashSet::new()).unwrap(), 0);
    }
}
