//! Verified, memory-only attachment viewing. Never interpret a filename or URL.
use crate::ffi;
use anyhow::{Result, ensure};
use cords_client_core::client::PreparedAttachmentDownload;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU8, Ordering};

pub(super) const fn limit(expanded: bool) -> usize {
    if expanded {
        cords_protocol::attachments::MAX_PLAINTEXT_BYTES as usize
    } else {
        MAX_BYTES
    }
}

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT: usize = 64 * 1024;

impl std::fmt::Debug for ffi::FilePreview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FilePreview")
            .finish_non_exhaustive()
    }
}

struct Buffer(Vec<u8>, usize);
impl Default for Buffer {
    fn default() -> Self {
        Self(Vec::new(), MAX_BYTES)
    }
}
impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.1.saturating_sub(self.0.len()) {
            return Err(io::Error::other("Preview exceeds the reserved length"));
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

pub(super) async fn inline(
    download: PreparedAttachmentDownload,
    expanded: bool,
    percent: &AtomicU8,
) -> Result<ffi::FilePreview> {
    // Cancellation can detach spawn_blocking. Keep its permit until the
    // allocation has really been released or handed to the single-result slot.
    static DECODE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = DECODE.acquire().await?;
    let length = usize::try_from(download.plaintext_len())?;
    ensure!(
        length > 0 && length <= limit(expanded),
        "Oversized inline media"
    );
    let mut bytes = Buffer(Vec::new(), length);
    bytes.0.try_reserve_exact(length)?;
    download
        .verify(&mut bytes, |done, total| {
            if total > 0 {
                percent.store(
                    u8::try_from((100 * done / total).min(99)).unwrap_or(99),
                    Ordering::Relaxed,
                );
            }
        })
        .await?;
    ensure!(bytes.0.len() == length, "Incomplete media");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let audio_only = pcm_wave(&bytes.0);
        if audio_only || prepare_movie(&mut bytes.0) {
            return Ok(ffi::FilePreview {
                video: bytes.0,
                audio_only,
                ..Default::default()
            });
        }
        let image = decode(bytes.0)?;
        ensure!(!image.rgba.is_empty(), "Unsupported inline image");
        Ok(image)
    })
    .await?
}

// Accept the canonical PCM WAVE layout only. No playlists, optional
// metadata, codec lookup by extension, URLs or external data references.
fn pcm_wave(b: &[u8]) -> bool {
    let Some(header) = b.get(..44) else {
        return false;
    };
    let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap_or_default());
    let short = |i| u16::from_le_bytes(header[i..i + 2].try_into().unwrap_or_default());
    let stride = u32::from(short(32));
    let rate = word(24);
    &header[..4] == b"RIFF"
        && word(4) as usize == b.len() - 8
        && &header[8..16] == b"WAVEfmt "
        && word(16) == 16
        && short(20) == 1
        && matches!(short(22), 1 | 2)
        && matches!(short(34), 8 | 16 | 24 | 32)
        && (8000..=192000).contains(&rate)
        && stride == u32::from(short(22)) * u32::from(short(34)) / 8
        && word(28) == stride * rate
        && &header[36..40] == b"data"
        && word(40) > 0
        && word(40).is_multiple_of(stride)
        && word(40) as usize == b.len() - 44
}

// Only non-fragmented ISO media with local, self-contained track references.
// Reject extended sizes, malformed boxes, playlists and external media sources.
fn prepare_movie(bytes: &mut [u8]) -> bool {
    fn word(b: &[u8]) -> Option<u32> {
        Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
    }
    fn boxes(mut b: &mut [u8], stage: usize) -> Option<bool> {
        let mut found = false;
        let mut data = false;
        while !b.is_empty() {
            let n = usize::try_from(word(b)?).ok()?;
            let (atom, remaining) = b.split_at_mut_checked(n)?;
            let (head, body) = atom.split_at_mut_checked(8)?;
            b = remaining;
            match (stage, &head[4..]) {
                // Media backends may print descriptive tags to stderr. Remove
                // them only from the verified playback copy, keeping offsets.
                (_, b"udta" | b"meta") => {
                    head[4..].copy_from_slice(b"free");
                    body.fill(0);
                }
                (3, b"hdlr") => body.get_mut(24..)?.fill(0),
                (0, b"mdat") => data = !body.is_empty(),
                (0, b"moov") | (1, b"trak") | (2, b"mdia") | (3, b"minf") | (4, b"dinf") => {
                    if !boxes(body, stage + 1)? {
                        return None;
                    }
                    found = true;
                }
                (2, b"tkhd") => {
                    let size = body.get(body.len().checked_sub(8)?..)?;
                    if word(size)? >> 16 > 4096 || word(size.get(4..)?)? >> 16 > 4096 {
                        return None;
                    }
                    data = true;
                }
                (5, b"dref") => {
                    if body.len() != 20
                        || word(body.get(4..)?)? != 1
                        || word(body.get(8..)?)? != 12
                        || body.get(12..16)? != b"url "
                        || word(body.get(16..)?)? != 1
                    {
                        return None;
                    }
                    found = true;
                }
                (_, b"moof" | b"mvex" | b"cmov" | b"rmra" | b"rdrf")
                    if stage == 0 || stage == 1 =>
                {
                    return None;
                }
                _ => {}
            }
        }
        Some(found && (!matches!(stage, 0 | 2) || data))
    }
    bytes.len() <= limit(true) && bytes.get(4..8) == Some(b"ftyp") && boxes(bytes, 0) == Some(true)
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
    fn audio_requires_exact_pcm_and_matching_length() {
        let mut wav = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x04\0\0\0\0\0\0\0".to_vec();
        assert!(pcm_wave(&wav));
        for end in 0..wav.len() {
            assert!(!pcm_wave(&wav[..end]));
        }
        wav[32] = 0;
        assert!(!pcm_wave(&wav));
        assert!(limit(true) > limit(false));
    }

    #[test]
    fn movie_requires_internal_references_and_bounded_dimensions() {
        fn atom(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let len = u32::try_from(payload.len() + 8).unwrap().to_be_bytes();
            [&len[..], name, payload].concat()
        }
        let sample = |flags: u8, width: u32| {
            let url = atom(b"url ", &[0, 0, 0, flags]);
            let dref = atom(b"dref", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &url].concat());
            let media = atom(b"mdia", &atom(b"minf", &atom(b"dinf", &dref)));
            let size = atom(
                b"tkhd",
                &[(width << 16).to_be_bytes(), (180u32 << 16).to_be_bytes()].concat(),
            );
            [
                atom(b"ftyp", b"isom"),
                atom(b"moov", &atom(b"trak", &[size, media].concat())),
                atom(b"mdat", b"x"),
            ]
            .concat()
        };
        assert!(prepare_movie(&mut sample(1, 320)));
        assert!(!prepare_movie(&mut sample(0, 320)));
        assert!(!prepare_movie(&mut sample(1, 8000)));
        assert!(!prepare_movie(
            &mut b"#EXTM3U\nhttps://example.org/test".to_vec()
        ));
        let good = sample(1, 320);
        let mut tagged = [good.clone(), atom(b"udta", b"private tag")].concat();
        assert!(prepare_movie(&mut tagged));
        assert!(tagged.starts_with(&good) && tagged.ends_with(&[0; 11]));
        for cut in 0..good.len() {
            assert!(!prepare_movie(&mut good[..cut].to_vec()));
        }
    }

    #[test]
    fn preview_rejects_binary_corruption_and_limits_plaintext() -> Result<()> {
        assert!(decode(b"\x89PNG\r\n\x1a\nbroken".to_vec()).is_err());
        assert!(decode(vec![0; 20]).is_err());
        assert!(decode(vec![b'a'; MAX_TEXT + 1]).is_err());
        let text = "<img src='https://invalid.example/image'>";
        let file = decode(text.as_bytes().to_vec())?;
        assert_eq!(file.text, text);
        assert!(file.rgba.is_empty());
        let mut sink = Buffer(vec![0; MAX_BYTES], MAX_BYTES);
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
