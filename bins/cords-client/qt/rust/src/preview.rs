//! Explicit, memory-only attachment viewing. Never interpret a filename or URL.
use crate::ffi;
use anyhow::{Result, ensure};
use cords_client_core::client::PreparedAttachmentDownload;
use std::io::{self, Write};

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT: usize = 64 * 1024;

impl std::fmt::Debug for ffi::FilePreview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("FilePreview").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Buffer(Vec<u8>);
impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(io::Error::other("Preview exceeds 8 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) async fn verified(
    download: PreparedAttachmentDownload,
    progress: impl FnMut(u64, u64),
) -> Result<ffi::FilePreview> {
    ensure!(
        download.plaintext_len() <= MAX_BYTES as u64,
        "Preview is limited to 8 MiB. Choose Save to keep the file."
    );
    let mut bytes = Buffer::default();
    download.verify(&mut bytes, progress).await?;
    tokio::task::spawn_blocking(move || decode(bytes.0)).await?
}

fn decode(bytes: Vec<u8>) -> Result<ffi::FilePreview> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_BYTES,
        "Invalid preview size"
    );
    if bytes.len() <= MAX_TEXT
        && let Ok(text) = std::str::from_utf8(&bytes)
        && text
            .chars()
            .all(|ch| !ch.is_control() || matches!(ch, '\r' | '\n' | '\t'))
    {
        return Ok(ffi::FilePreview {
            text: text.into(),
            ..Default::default()
        });
    }
    let invalid = || anyhow::anyhow!("Cannot preview this file. Choose Save to keep it.");
    let mut decoder = cords_avatar_source::SourceDecoder::new(bytes).map_err(|_| invalid())?;
    ensure!(
        u64::from(decoder.width()) * u64::from(decoder.height()) <= 16_777_216,
        "Image is too large to preview. Choose Save to keep it."
    );
    let mut frame = decoder
        .next_frame()
        .map_err(|_| invalid())?
        .ok_or_else(invalid)?;
    let (w, h) = (frame.width(), frame.height());
    let scale = w.max(h).max(1024);
    let width = (w * 1024 / scale).max(1);
    let height = (h * 1024 / scale).max(1);
    frame
        .crop_resize(0, 0, w, h, width, height)
        .map_err(|_| invalid())?;
    let bits = frame.bits();
    let pixels = frame.take_pixels();
    let rgba = match bits {
        8 => pixels,
        16 => pixels.into_iter().skip(1).step_by(2).collect(),
        _ => return Err(invalid()),
    };
    ensure!(
        rgba.len() == (width * height * 4) as usize,
        "Invalid preview pixels"
    );
    Ok(ffi::FilePreview {
        width,
        height,
        rgba,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_rejects_binary_corruption_and_limits_plaintext() -> Result<()> {
        assert!(decode(b"\x89PNG\r\n\x1a\nbroken".to_vec()).is_err());
        assert!(decode(vec![0; 20]).is_err());
        assert!(decode(vec![b'a'; MAX_TEXT + 1]).is_err());
        let text = "<img src='https://invalid.example/image'>";
        let file = decode(text.as_bytes().to_vec())?;
        assert_eq!(file.text, text);
        assert!(file.rgba.is_empty());
        let mut sink = Buffer(vec![0; MAX_BYTES]);
        assert!(sink.write_all(&[1]).is_err());
        Ok(())
    }

    #[test]
    fn local_image_becomes_only_bounded_rgba() -> Result<()> {
        let preview = decode(include_bytes!("../../assets/128x128.png").to_vec())?;
        assert_eq!((preview.width, preview.height), (128, 128));
        assert_eq!(preview.rgba.len(), 128 * 128 * 4);
        assert!(preview.text.is_empty());
        Ok(())
    }
}
