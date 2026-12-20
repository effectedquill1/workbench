use gtk::glib;
use serde_json::{Value, json};

const MAX_WIDTH: u64 = 640;
const MAX_HEIGHT: u64 = 300;
const MAX_ENCODED_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_LINE_BYTES: usize = MAX_ENCODED_BYTES + 64 * 1024;
const MAX_INPUT_BYTES: usize = 1024;

type Frame = (u64, (u16, u16), Vec<u8>);

/// Parses and validates a single Herdr `terminal.frame` JSON line.
///
/// Returns `(seq, dimensions, decoded_bytes)` on success, leaving ANSI handling to the caller.
pub fn frame(line: &[u8], previous: Option<u64>) -> Option<Frame> {
    if line.is_empty() || line.len() > MAX_LINE_BYTES {
        return None;
    }
    let value: Value = serde_json::from_slice(line).ok()?;
    let obj = value.as_object()?;

    if obj.get("type")?.as_str()? != "terminal.frame" {
        return None;
    }
    if obj.get("encoding")?.as_str()? != "ansi" {
        return None;
    }

    let width = obj.get("width")?.as_u64()?;
    let height = obj.get("height")?.as_u64()?;
    if !(1..=MAX_WIDTH).contains(&width) || !(1..=MAX_HEIGHT).contains(&height) {
        return None;
    }

    let full = obj.get("full")?.as_bool()?;
    let seq = obj.get("seq")?.as_u64()?;
    match previous {
        None => {
            if seq != 1 || !full {
                return None;
            }
        }
        Some(prev) => {
            if seq != prev.checked_add(1)? {
                return None;
            }
        }
    }

    let encoded = obj.get("bytes")?.as_str()?;
    if encoded.len() > MAX_ENCODED_BYTES {
        return None;
    }
    if !encoded
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        return None;
    }
    let decoded = glib::base64_decode(encoded);
    if glib::base64_encode(&decoded).as_str() != encoded {
        return None;
    }

    Some((seq, (width as u16, height as u16), decoded))
}

/// Encodes non-empty terminal input (`<= 1024` bytes) as a newline-terminated JSON command.
pub fn input(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return None;
    }
    let encoded = glib::base64_encode(bytes);
    let payload = json!({
        "type": "terminal.input",
        "bytes": encoded.as_str(),
    });
    let mut line = serde_json::to_vec(&payload).ok()?;
    line.push(b'\n');
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_frame(full: bool, width: u64, height: u64, seq: u64, raw: &[u8]) -> Vec<u8> {
        let encoded = glib::base64_encode(raw);
        let mut out = serde_json::to_vec(&json!({
            "type": "terminal.frame",
            "full": full,
            "encoding": "ansi",
            "width": width,
            "height": height,
            "seq": seq,
            "bytes": encoded.as_str(),
        }))
        .unwrap();
        out.push(b'\n');
        out
    }

    #[test]
    fn valid_frame_sequence_and_raw_bytes() {
        let first_payload = b"\x1b[2Jhello \xc4\x9f";
        let line1 = make_frame(true, 119, 40, 1, first_payload);
        assert_eq!(
            frame(&line1, None),
            Some((1, (119, 40), first_payload.to_vec()))
        );

        // Trailing newline is optional; incremental frames may set full=false or full=true.
        let line2 = make_frame(false, 1, 1, 2, b"");
        assert_eq!(
            frame(&line2[..line2.len() - 1], Some(1)),
            Some((2, (1, 1), Vec::new()))
        );

        let line3 = make_frame(true, MAX_WIDTH, MAX_HEIGHT, 3, b"\x00\xff");
        assert_eq!(
            frame(&line3, Some(2)),
            Some((3, (640, 300), vec![0x00, 0xff]))
        );
    }

    #[test]
    fn rejects_closed_malformed_and_bad_metadata() {
        let closed = br#"{"type":"terminal.closed","reason":"eof"}"#;
        assert_eq!(frame(closed, None), None);
        assert_eq!(frame(closed, Some(1)), None);

        assert_eq!(frame(b"", None), None);
        assert_eq!(frame(b"not json", None), None);
        assert_eq!(frame(b"[]", None), None);
        assert_eq!(frame(b"{}{}", None), None);

        for bad in [
            json!({"type": "other", "full": true, "encoding": "ansi", "width": 80, "height": 24, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "utf8", "width": 80, "height": 24, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": "yes", "encoding": "ansi", "width": 80, "height": 24, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "ansi", "width": 0, "height": 24, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "ansi", "width": 641, "height": 24, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "ansi", "width": 80, "height": 0, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "ansi", "width": 80, "height": 301, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "ansi", "width": 80.5, "height": 24, "seq": 1, "bytes": ""}),
            json!({"type": "terminal.frame", "full": true, "encoding": "ansi", "width": 80, "height": 24, "seq": 1, "bytes": 123}),
        ] {
            let line = serde_json::to_vec(&bad).unwrap();
            assert_eq!(frame(&line, None), None, "expected reject for {bad}");
        }
    }

    #[test]
    fn sequence_rules_and_overflow() {
        assert_eq!(frame(&make_frame(false, 80, 24, 1, b"a"), None), None);
        assert_eq!(frame(&make_frame(true, 80, 24, 0, b"a"), None), None);
        assert_eq!(frame(&make_frame(true, 80, 24, 2, b"a"), None), None);

        assert_eq!(frame(&make_frame(false, 80, 24, 1, b"a"), Some(1)), None);
        assert_eq!(frame(&make_frame(false, 80, 24, 3, b"a"), Some(1)), None);
        assert_eq!(frame(&make_frame(false, 80, 24, 1, b"a"), Some(2)), None);
        assert_eq!(
            frame(&make_frame(false, 80, 24, u64::MAX, b"a"), Some(u64::MAX)),
            None
        );
    }

    #[test]
    fn base64_canonical_and_size_boundaries() {
        for bad_b64 in [
            "aGVsbG8",    // missing padding
            "aGVs\nbG8=", // embedded newline
            " aGVsbG8=",  // leading whitespace
            "AB==",       // non-canonical padding bits
            "aGVs!bG8=",  // invalid character
            "aGVs\0bG8=", // NUL byte
            "-_==",       // URL-safe alphabet
        ] {
            let line = serde_json::to_vec(&json!({
                "type": "terminal.frame",
                "full": true,
                "encoding": "ansi",
                "width": 80,
                "height": 24,
                "seq": 1,
                "bytes": bad_b64,
            }))
            .unwrap();
            assert_eq!(frame(&line, None), None, "expected reject for {bad_b64:?}");
        }

        // Exact 4 MiB encoded limit (3 MiB raw -> 4 MiB base64).
        let max_raw = vec![b'x'; 3 * 1024 * 1024];
        let ok_line = make_frame(true, 80, 24, 1, &max_raw);
        let (seq, _, decoded) = frame(&ok_line, None).expect("4 MiB encoded should succeed");
        assert_eq!(seq, 1);
        assert_eq!(decoded.len(), max_raw.len());

        // One byte over 3 MiB raw -> 4 MiB + 4 bytes base64 -> rejected.
        let too_big = vec![b'x'; 3 * 1024 * 1024 + 1];
        let bad_line = make_frame(true, 80, 24, 1, &too_big);
        assert_eq!(frame(&bad_line, None), None);
    }

    #[test]
    fn input_encoding_and_boundaries() {
        assert_eq!(input(b""), None);
        assert_eq!(input(&vec![b'a'; MAX_INPUT_BYTES + 1]), None);

        let sample = b"ls -la \xc4\x9f\r\n\x03";
        let line = input(sample).expect("valid input");
        assert_eq!(line.last(), Some(&b'\n'));
        assert_eq!(line.iter().filter(|&&b| b == b'\n').count(), 1);
        let parsed: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(parsed["type"], "terminal.input");
        assert_eq!(parsed.as_object().unwrap().len(), 2);
        let b64 = parsed["bytes"].as_str().unwrap();
        assert_eq!(glib::base64_decode(b64), sample);

        let max_in = vec![0xab; MAX_INPUT_BYTES];
        let max_line = input(&max_in).expect("1024 bytes should succeed");
        assert_eq!(max_line.last(), Some(&b'\n'));
        let parsed: Value = serde_json::from_slice(&max_line).unwrap();
        assert_eq!(
            glib::base64_decode(parsed["bytes"].as_str().unwrap()),
            max_in
        );
    }
}
