use crate::cbor::Value;
use crate::error::Result;
use crate::events::MessageEvent;
use crate::executor::HostFuture;
use crate::host;
use crate::ids::{ChatId, MessageId};
use serde::Deserialize;

/// Downloaded or local media payload (`media.get`, `messages.outgoing_file`, `users.photo`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MediaData {
    /// Media kind (`photo`, `video`, `file`, `voice`, ...).
    #[serde(default)]
    pub kind: String,
    /// MIME type.
    #[serde(default)]
    pub mime: String,
    /// File name.
    #[serde(default)]
    pub name: String,
    /// Raw file bytes.
    #[serde(default)]
    pub data: Vec<u8>,
}

/// Media retrieval namespace (`media.read`, `media.download`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct MediaApi;

impl MediaApi {
    /// Fetches a message's media file synchronously.
    pub fn get(
        &self,
        chat: ChatId,
        message: MessageId,
        thumbnail: bool,
        download: bool,
        progress: bool,
    ) -> Result<MediaData> {
        host::call_typed(
            "media.get",
            Some(build_media_get_args(
                chat, message, thumbnail, download, progress,
            )),
        )
    }

    /// Fetches (and optionally downloads) a message's media file asynchronously.
    pub fn get_async(
        &self,
        chat: ChatId,
        message: MessageId,
        thumbnail: bool,
        download: bool,
        progress: bool,
    ) -> HostFuture<MediaData> {
        HostFuture::start(
            "media.get",
            Some(build_media_get_args(
                chat, message, thumbnail, download, progress,
            )),
        )
    }

    /// Lists messages containing media of `kind` (`photo`, `video`, `photo_video`, `file`, `voice`, `round`, `audio`, `gif`, or `any`).
    pub fn list(
        &self,
        chat: ChatId,
        kind: &str,
        limit: i64,
        before: MessageId,
    ) -> Result<Vec<MessageEvent>> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("kind".to_string(), Value::from(kind)),
            ("limit".to_string(), Value::Int(limit)),
        ];
        if before.0 != 0 {
            entries.push(("before".to_string(), Value::Int(before.0)));
        }
        host::call_typed("media.list", Some(Value::Map(entries)))
    }
}

fn build_media_get_args(
    chat: ChatId,
    message: MessageId,
    thumbnail: bool,
    download: bool,
    progress: bool,
) -> Value {
    let mut entries = vec![
        ("chat".to_string(), Value::Int(chat.0)),
        ("message".to_string(), Value::Int(message.0)),
        ("thumbnail".to_string(), Value::Bool(thumbnail)),
    ];
    if download {
        entries.push(("download".to_string(), Value::Bool(true)));
    }
    if progress {
        entries.push(("progress".to_string(), Value::Bool(true)));
    }
    Value::Map(entries)
}

/// Output image encoding format (`image.process`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "fixed set of host image encoder formats"
)]
pub enum ImageFormat {
    /// Lossless PNG.
    Png,
    /// Lossy JPEG.
    Jpeg,
    /// WebP.
    Webp,
}

impl ImageFormat {
    fn as_wire(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
        }
    }
}

/// Resize fit strategy for [`ImageApi::resize`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "fixed set of host image resize fit modes"
)]
pub enum ResizeFit {
    /// Fit completely inside the target box preserving aspect ratio.
    #[default]
    Contain,
    /// Fill the target box cropping overflow.
    Cover,
    /// Stretch to exact dimensions.
    Exact,
}

impl ResizeFit {
    fn as_wire(self) -> &'static str {
        match self {
            Self::Contain => "contain",
            Self::Cover => "cover",
            Self::Exact => "exact",
        }
    }
}

/// Decoded image metadata returned by [`ImageApi::info`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ImageInfo {
    /// Detected format (`"png"`, `"jpeg"`, or `"webp"`).
    #[serde(default)]
    pub format: String,
    /// Image width in pixels.
    #[serde(default)]
    pub width: i64,
    /// Image height in pixels.
    #[serde(default)]
    pub height: i64,
}

/// Processed image output returned by `image.resize`, `image.convert`, and `image.crop`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ImageResult {
    /// Output format.
    #[serde(default)]
    pub format: String,
    /// Output width in pixels.
    #[serde(default)]
    pub width: i64,
    /// Output height in pixels.
    #[serde(default)]
    pub height: i64,
    /// Encoded image bytes.
    #[serde(default)]
    pub data: Vec<u8>,
}

/// Crop rectangle coordinates in pixels for [`ImageApi::crop`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "plain rectangle coordinate record"
)]
pub struct CropRect {
    /// Left offset in pixels.
    pub x: i64,
    /// Top offset in pixels.
    pub y: i64,
    /// Crop width in pixels.
    pub width: i64,
    /// Crop height in pixels.
    pub height: i64,
}

/// Host-side image processing namespace (`image.process`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ImageApi;

impl ImageApi {
    /// Inspects format and dimensions of an encoded image.
    pub fn info(&self, data: Vec<u8>) -> Result<ImageInfo> {
        host::call_typed(
            "image.info",
            Some(Value::Map(vec![("data".to_string(), Value::Bytes(data))])),
        )
    }

    /// Resizes an image into `width x height`.
    pub fn resize(
        &self,
        data: Vec<u8>,
        width: i64,
        height: i64,
        fit: ResizeFit,
        format: Option<ImageFormat>,
        quality: i64,
    ) -> Result<ImageResult> {
        let mut entries = vec![
            ("data".to_string(), Value::Bytes(data)),
            ("fit".to_string(), Value::from(fit.as_wire())),
            ("quality".to_string(), Value::Int(quality)),
        ];
        if width > 0 {
            entries.push(("width".to_string(), Value::Int(width)));
        }
        if height > 0 {
            entries.push(("height".to_string(), Value::Int(height)));
        }
        if let Some(fmt) = format {
            entries.push(("format".to_string(), Value::from(fmt.as_wire())));
        }
        host::call_typed("image.resize", Some(Value::Map(entries)))
    }

    /// Re-encodes an image into `format` with `quality` (`1..=100`).
    pub fn convert(&self, data: Vec<u8>, format: ImageFormat, quality: i64) -> Result<ImageResult> {
        host::call_typed(
            "image.convert",
            Some(Value::Map(vec![
                ("data".to_string(), Value::Bytes(data)),
                ("format".to_string(), Value::from(format.as_wire())),
                ("quality".to_string(), Value::Int(quality)),
            ])),
        )
    }

    /// Crops a rectangular region from an image.
    pub fn crop(
        &self,
        data: Vec<u8>,
        rect: CropRect,
        format: Option<ImageFormat>,
        quality: i64,
    ) -> Result<ImageResult> {
        let mut entries = vec![
            ("data".to_string(), Value::Bytes(data)),
            ("x".to_string(), Value::Int(rect.x)),
            ("y".to_string(), Value::Int(rect.y)),
            ("width".to_string(), Value::Int(rect.width)),
            ("height".to_string(), Value::Int(rect.height)),
            ("quality".to_string(), Value::Int(quality)),
        ];
        if let Some(fmt) = format {
            entries.push(("format".to_string(), Value::from(fmt.as_wire())));
        }
        host::call_typed("image.crop", Some(Value::Map(entries)))
    }
}
