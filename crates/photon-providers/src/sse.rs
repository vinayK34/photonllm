// Copyright 2026 Vinay Kumar
// SPDX-License-Identifier: Apache-2.0

//! Incremental Server-Sent-Events / NDJSON framing.
//!
//! Works on raw bytes so multi-byte UTF-8 split across network reads is safe,
//! and accepts both `\n` and `\r\n` line endings.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Debug, Default)]
pub struct LineFramer {
    buf: Vec<u8>,
}

impl LineFramer {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Pop the next complete line (without the terminator).
    pub fn next_line(&mut self) -> Option<String> {
        let pos = self.buf.iter().position(|b| *b == b'\n')?;
        let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Some(String::from_utf8_lossy(&line).into_owned())
    }

    /// Remaining unterminated bytes (used at end of stream).
    pub fn take_rest(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            return None;
        }
        let rest = std::mem::take(&mut self.buf);
        Some(String::from_utf8_lossy(&rest).trim_end_matches('\r').to_string())
    }
}

#[derive(Debug, Default)]
pub struct SseParser {
    lines: LineFramer,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<SseEvent>) {
        self.lines.push(bytes);
        while let Some(line) = self.lines.next_line() {
            self.line(line, out);
        }
    }

    /// Flush a trailing event that was not followed by a blank line.
    pub fn finish(&mut self, out: &mut Vec<SseEvent>) {
        if let Some(rest) = self.lines.take_rest() {
            self.line(rest, out);
        }
        self.dispatch(out);
    }

    fn line(&mut self, line: String, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            self.dispatch(out);
            return;
        }
        if line.starts_with(':') {
            return; // comment / keep-alive
        }
        let (field, value) = match line.find(':') {
            Some(i) => {
                let v = &line[i + 1..];
                (&line[..i], v.strip_prefix(' ').unwrap_or(v))
            }
            None => (line.as_str(), ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            _ => {}
        }
    }

    fn dispatch(&mut self, out: &mut Vec<SseEvent>) {
        if self.data.is_empty() {
            self.event = None;
            return;
        }
        out.push(SseEvent { event: self.event.take(), data: self.data.join("\n") });
        self.data.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_split_events() {
        let mut p = SseParser::default();
        let mut out = vec![];
        p.push(b"event: a\r\ndata: {\"x\":", &mut out);
        assert!(out.is_empty());
        p.push(b"1}\r\n\r\n: ping\n\ndata: [DONE]\n\n", &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].event.as_deref(), Some("a"));
        assert_eq!(out[0].data, "{\"x\":1}");
        assert_eq!(out[1].data, "[DONE]");
    }

    #[test]
    fn utf8_split_across_reads() {
        let mut p = SseParser::default();
        let mut out = vec![];
        let s = "data: héllo\n\n".as_bytes();
        p.push(&s[..8], &mut out);
        p.push(&s[8..], &mut out);
        assert_eq!(out[0].data, "héllo");
    }

    #[test]
    fn finish_flushes_trailing() {
        let mut p = SseParser::default();
        let mut out = vec![];
        p.push(b"data: tail", &mut out);
        p.finish(&mut out);
        assert_eq!(out[0].data, "tail");
    }
}
