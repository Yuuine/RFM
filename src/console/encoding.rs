//! Incremental conversion between UTF-8 wire bytes and Windows UTF-16 records.

/// Incremental UTF-8 decoder for terminal output bytes that may be split
/// across frames. Invalid sequences are replaced with U+FFFD; a trailing
/// incomplete sequence is kept until more bytes arrive.
#[derive(Debug, Default)]
pub(super) struct Utf8StreamDecoder {
    pending: Vec<u8>,
}

impl Utf8StreamDecoder {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn push(&mut self, bytes: &[u8], out: &mut String) {
        self.pending.extend_from_slice(bytes);
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    out.push_str(text);
                    self.pending.clear();
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    if valid > 0 {
                        if let Ok(text) = std::str::from_utf8(&self.pending[..valid]) {
                            out.push_str(text);
                        }
                        self.pending.drain(..valid);
                    }
                    match error.error_len() {
                        Some(len) => {
                            out.push('\u{FFFD}');
                            self.pending.drain(..len);
                        }
                        None => break,
                    }
                }
            }
        }
    }
}

/// Incremental UTF-16 code unit accumulator for console key events: pairs
/// surrogates that arrive in separate KEY_EVENT records and turns unpaired
/// surrogates into U+FFFD.
#[derive(Debug, Default)]
pub(super) struct Utf16Input {
    pending_high: Option<u16>,
}

impl Utf16Input {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn push_unit(&mut self, unit: u16, out: &mut String) {
        if let Some(high) = self.pending_high.take() {
            if (0xDC00..=0xDFFF).contains(&unit) {
                let code =
                    0x1_0000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00);
                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                return;
            }
            out.push('\u{FFFD}');
        }
        match unit {
            0xD800..=0xDBFF => self.pending_high = Some(unit),
            0xDC00..=0xDFFF => out.push('\u{FFFD}'),
            _ => out.push(char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}')),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_stream_decoder_handles_split_and_invalid_bytes() {
        let mut decoder = Utf8StreamDecoder::new();
        let mut out = String::new();
        let text = "中文\r\n";
        let bytes = text.as_bytes();
        for byte in &bytes[..2] {
            decoder.push(std::slice::from_ref(byte), &mut out);
        }
        assert_eq!(out, "");
        decoder.push(&bytes[2..], &mut out);
        assert_eq!(out, text);

        let mut decoder = Utf8StreamDecoder::new();
        let mut out = String::new();
        decoder.push(&[0xff, b'a'], &mut out);
        assert_eq!(out, "\u{FFFD}a");

        let mut decoder = Utf8StreamDecoder::new();
        let mut out = String::new();
        decoder.push(&[0xE4, 0xB8], &mut out);
        assert_eq!(out, "");
        decoder.push(&[0xAD], &mut out);
        assert_eq!(out, "中");
    }

    #[test]
    fn utf16_input_pairs_surrogates_across_records() {
        let mut input = Utf16Input::new();
        let mut out = String::new();
        input.push_unit(0x4E2D, &mut out);
        assert_eq!(out, "中");

        // U+1F600 = D83D DE00, delivered as two separate units.
        let mut input = Utf16Input::new();
        let mut out = String::new();
        input.push_unit(0xD83D, &mut out);
        assert_eq!(out, "");
        input.push_unit(0xDE00, &mut out);
        assert_eq!(out, "😀");

        // A lone high surrogate followed by a normal char becomes U+FFFD.
        let mut input = Utf16Input::new();
        let mut out = String::new();
        input.push_unit(0xD83D, &mut out);
        input.push_unit(b'a' as u16, &mut out);
        assert_eq!(out, "\u{FFFD}a");

        // A lone low surrogate becomes U+FFFD.
        let mut input = Utf16Input::new();
        let mut out = String::new();
        input.push_unit(0xDE00, &mut out);
        assert_eq!(out, "\u{FFFD}");
    }
}
