//! Length-prefixed frames shared by the SSH task and the Windows helper.

use std::collections::VecDeque;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Largest frame payload accepted on either pipe.
pub(crate) const MAX_FRAME_LEN: usize = 1024 * 1024;
/// Chunk size used when splitting terminal data into frames.
pub(crate) const MAX_CHUNK_LEN: usize = 16 * 1024;

// Helper -> parent tags.
const TAG_HELLO: u8 = 1;
const TAG_INPUT: u8 = 2;
const TAG_RESIZE: u8 = 3;
// Parent -> helper tags.
const TAG_TITLE: u8 = 1;
const TAG_OUTPUT: u8 = 2;
const TAG_FATAL: u8 = 3;

/// Frame decoded from the helper -> parent pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HelperMessage {
    /// First frame after connecting: the random token given to the helper.
    Hello(Vec<u8>),
    /// Raw VT bytes typed in the console (UTF-8).
    Input(Vec<u8>),
    /// Console viewport size in columns and rows.
    Resize { cols: u16, rows: u16 },
}

/// Frame decoded from the parent -> helper pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParentMessage {
    /// Window title text.
    Title(String),
    /// Terminal output bytes (UTF-8, xterm VT sequences).
    Output(Vec<u8>),
    /// A fatal notice shown in the console before waiting for a key press.
    Fatal(String),
}

/// One undecoded frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawFrame {
    pub(crate) tag: u8,
    pub(crate) payload: Vec<u8>,
}

/// Protocol / pipe errors (no payload details on purpose: logs only record
/// the kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameError {
    TooLarge,
    Protocol,
    Io,
}

// ---------------------------------------------------------------------------
// Wire codec
// ---------------------------------------------------------------------------

fn encode_frame(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + payload.len());
    out.push(tag);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

pub(crate) fn encode_hello(token: &str) -> Vec<u8> {
    encode_frame(TAG_HELLO, token.as_bytes())
}

pub(crate) fn encode_input(bytes: &[u8]) -> Vec<u8> {
    encode_frame(TAG_INPUT, bytes)
}

pub(crate) fn encode_resize(cols: u16, rows: u16) -> Vec<u8> {
    let mut payload = [0u8; 4];
    payload[..2].copy_from_slice(&cols.to_le_bytes());
    payload[2..].copy_from_slice(&rows.to_le_bytes());
    encode_frame(TAG_RESIZE, &payload)
}

pub(crate) fn encode_title(title: &str) -> Vec<u8> {
    encode_frame(TAG_TITLE, title.as_bytes())
}

pub(crate) fn encode_output(bytes: &[u8]) -> Vec<u8> {
    encode_frame(TAG_OUTPUT, bytes)
}

pub(crate) fn encode_fatal(message: &str) -> Vec<u8> {
    encode_frame(TAG_FATAL, message.as_bytes())
}

pub(crate) fn decode_helper_message(tag: u8, payload: &[u8]) -> Result<HelperMessage, FrameError> {
    match tag {
        TAG_HELLO => Ok(HelperMessage::Hello(payload.to_vec())),
        TAG_INPUT => Ok(HelperMessage::Input(payload.to_vec())),
        TAG_RESIZE if payload.len() == 4 => {
            let cols = u16::from_le_bytes([payload[0], payload[1]]);
            let rows = u16::from_le_bytes([payload[2], payload[3]]);
            Ok(HelperMessage::Resize { cols, rows })
        }
        _ => Err(FrameError::Protocol),
    }
}

pub(crate) fn decode_parent_frame(tag: u8, payload: &[u8]) -> Result<ParentMessage, FrameError> {
    match tag {
        TAG_TITLE => std::str::from_utf8(payload)
            .map(|title| ParentMessage::Title(title.to_string()))
            .map_err(|_| FrameError::Protocol),
        TAG_OUTPUT => Ok(ParentMessage::Output(payload.to_vec())),
        TAG_FATAL => std::str::from_utf8(payload)
            .map(|message| ParentMessage::Fatal(message.to_string()))
            .map_err(|_| FrameError::Protocol),
        _ => Err(FrameError::Protocol),
    }
}

/// Incremental frame parser (handles partial and coalesced reads).
#[derive(Debug, Default)]
pub(crate) struct FrameDecoder {
    buffer: Vec<u8>,
}

impl FrameDecoder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    pub(crate) fn next_frame(&mut self) -> Result<Option<RawFrame>, FrameError> {
        if self.buffer.len() < 5 {
            return Ok(None);
        }
        let tag = self.buffer[0];
        let len = u32::from_le_bytes(
            self.buffer[1..5]
                .try_into()
                .expect("frame header length checked"),
        ) as usize;
        if len > MAX_FRAME_LEN {
            return Err(FrameError::TooLarge);
        }
        if self.buffer.len() < 5 + len {
            return Ok(None);
        }
        let payload = self.buffer[5..5 + len].to_vec();
        self.buffer.drain(..5 + len);
        Ok(Some(RawFrame { tag, payload }))
    }
}

/// Async frame reader over any byte stream (a named pipe in production, a
/// duplex stream in tests).
pub(crate) struct FrameStream<R> {
    reader: R,
    decoder: FrameDecoder,
    pending: VecDeque<RawFrame>,
}

impl<R: AsyncRead + Unpin> FrameStream<R> {
    pub(crate) fn new(reader: R) -> Self {
        Self {
            reader,
            decoder: FrameDecoder::new(),
            pending: VecDeque::new(),
        }
    }

    pub(super) fn put_back(&mut self, frame: RawFrame) {
        self.pending.push_back(frame);
    }

    pub(crate) async fn next_raw(&mut self) -> Result<Option<RawFrame>, FrameError> {
        if let Some(frame) = self.pending.pop_front() {
            return Ok(Some(frame));
        }
        loop {
            if let Some(frame) = self.decoder.next_frame()? {
                return Ok(Some(frame));
            }
            let mut buffer = [0u8; 4096];
            let read = self
                .reader
                .read(&mut buffer)
                .await
                .map_err(|_| FrameError::Io)?;
            if read == 0 {
                return Ok(None);
            }
            self.decoder.push(&buffer[..read]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_in_both_directions() {
        assert_eq!(
            decode_helper_message(TAG_HELLO, &encode_hello("tok")[5..]),
            Ok(HelperMessage::Hello(b"tok".to_vec()))
        );
        let input = encode_input(b"ls\r");
        assert_eq!(input[0], TAG_INPUT);
        assert_eq!(
            decode_helper_message(input[0], &input[5..]),
            Ok(HelperMessage::Input(b"ls\r".to_vec()))
        );
        let resize = encode_resize(132, 40);
        assert_eq!(
            decode_helper_message(resize[0], &resize[5..]),
            Ok(HelperMessage::Resize {
                cols: 132,
                rows: 40
            })
        );

        let title = encode_title("host — /srv");
        assert_eq!(
            decode_parent_frame(title[0], &title[5..]),
            Ok(ParentMessage::Title("host — /srv".to_string()))
        );
        let output = encode_output(b"\x1b[32mok\x1b[0m");
        assert_eq!(
            decode_parent_frame(output[0], &output[5..]),
            Ok(ParentMessage::Output(b"\x1b[32mok\x1b[0m".to_vec()))
        );
        let fatal = encode_fatal("done");
        assert_eq!(
            decode_parent_frame(fatal[0], &fatal[5..]),
            Ok(ParentMessage::Fatal("done".to_string()))
        );
    }

    #[test]
    fn malformed_frames_are_rejected() {
        assert_eq!(
            decode_helper_message(TAG_RESIZE, &[1, 2]),
            Err(FrameError::Protocol)
        );
        assert_eq!(decode_helper_message(9, &[]), Err(FrameError::Protocol));
        assert_eq!(decode_parent_frame(9, &[]), Err(FrameError::Protocol));
        assert_eq!(
            decode_parent_frame(TAG_TITLE, &[0xff]),
            Err(FrameError::Protocol)
        );
    }

    #[test]
    fn frame_decoder_handles_partial_and_coalesced_reads() {
        let mut decoder = FrameDecoder::new();
        let mut bytes = encode_input(b"hello");
        bytes.extend_from_slice(&encode_resize(80, 24));
        // Split across arbitrary byte boundaries; a frame appears only once
        // complete.
        let mut frames = Vec::new();
        for byte in &bytes {
            decoder.push(std::slice::from_ref(byte));
            while let Some(frame) = decoder.next_frame().expect("frame") {
                frames.push(frame);
            }
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].tag, TAG_INPUT);
        assert_eq!(frames[0].payload, b"hello");
        assert_eq!(frames[1].tag, TAG_RESIZE);
        assert_eq!(frames[1].payload, vec![80, 0, 24, 0]);

        // A second frame stays buffered until the rest arrives.
        let mut decoder = FrameDecoder::new();
        let bytes = encode_input(b"abc");
        decoder.push(&bytes[..4]);
        assert_eq!(decoder.next_frame(), Ok(None));
        decoder.push(&bytes[4..]);
        assert_eq!(
            decoder.next_frame(),
            Ok(Some(RawFrame {
                tag: TAG_INPUT,
                payload: b"abc".to_vec()
            }))
        );
    }

    #[test]
    fn frame_decoder_rejects_oversized_frames() {
        let mut decoder = FrameDecoder::new();
        let header = ((MAX_FRAME_LEN + 1) as u32).to_le_bytes();
        decoder.push(&[TAG_INPUT, header[0], header[1], header[2], header[3]]);
        assert_eq!(decoder.next_frame(), Err(FrameError::TooLarge));
    }
}
