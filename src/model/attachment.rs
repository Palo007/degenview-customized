//! An image the user attaches to a copilot message (chart Copilot and Pine Studio assistant).
//!
//! CONTRACT (shared by several modules): the type names, fields and function signatures here are
//! fixed. Bodies may be filled in or improved; do not rename or change signatures.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// At most this many images go with one message.
pub const MAX_PER_MESSAGE: usize = 4;
/// The long side of a sent image, in pixels; bigger images are scaled down first.
pub const MAX_SIDE_PX: u32 = 1568;
/// The most one prepared image may weigh (the Anthropic API limit).
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// The most read from a file or the clipboard before it is refused.
pub const MAX_READ_BYTES: usize = 20 * 1024 * 1024;

/// What a saved chat keeps of an image: the bytes live once on disk, named by `id`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttachmentRef {
    /// SHA-256 of the prepared bytes, lower-case hex. Also the file name stem on disk.
    pub id: String,
    /// "image/png", "image/jpeg", "image/webp" or "image/gif".
    pub media_type: String,
    /// The file name the user picked, or "Pasted image".
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// An image ready to send: its description and its prepared bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub meta: AttachmentRef,
    pub bytes: Arc<[u8]>,
}

impl Attachment {
    /// The bytes as standard base64 (no line breaks), for a request body.
    pub fn base64(&self) -> String {
        crate::model::encoding::base64_encode(&self.bytes)
    }

    /// How the image is named in text where its bytes are not sent: `[image: name]`.
    pub fn placeholder(&self) -> String {
        self.meta.placeholder()
    }
}

impl AttachmentRef {
    /// `[image: name]`.
    pub fn placeholder(&self) -> String {
        format!("[image: {}]", self.meta_name())
    }

    fn meta_name(&self) -> &str {
        if self.name.trim().is_empty() {
            "image"
        } else {
            self.name.trim()
        }
    }

    /// The file extension for `media_type` ("png", "jpg", "webp", "gif").
    pub fn extension(&self) -> &'static str {
        match self.media_type.as_str() {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            _ => "png",
        }
    }
}
