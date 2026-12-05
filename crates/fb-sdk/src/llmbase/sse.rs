//! Server-Sent Events parser.

use std::collections::VecDeque;
use std::io;

use bytes::Bytes;
use futures::StreamExt;
use futures::stream::{self, BoxStream};
use tokio::io::{AsyncRead, AsyncReadExt};

/// Longest line the parser accepts; a longer line ends the stream.
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
const READ_CHUNK_BYTES: usize = 16 * 1024;

/// One parsed event: its name and raw data payload. Multi-line data fields
/// are joined with `\n`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// Event name (`event:` field), empty if absent.
    pub event: String,
    /// Raw data payload.
    pub data: Vec<u8>,
}

/// Incremental SSE decoder: feed it bytes, it yields complete events.
#[derive(Debug, Default)]
pub struct SseDecoder {
    buf: Vec<u8>,
    event: String,
    data_parts: Vec<Vec<u8>>,
    overflowed: bool,
}

impl SseDecoder {
    /// Creates an empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds a chunk and returns the events it completed.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if self.overflowed {
            return out;
        }
        self.buf.extend_from_slice(chunk);
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            line.pop();
            self.handle_line(line, &mut out);
        }
        if self.buf.len() >= MAX_LINE_BYTES {
            self.overflowed = true;
            self.buf.clear();
        }
        out
    }

    /// Signals end of input: handles an unterminated last line and flushes a
    /// pending event.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.overflowed && !self.buf.is_empty() {
            let line = std::mem::take(&mut self.buf);
            self.handle_line(line, &mut out);
        }
        self.flush(&mut out);
        out
    }

    fn handle_line(&mut self, mut line: Vec<u8>, out: &mut Vec<SseEvent>) {
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.is_empty() {
            self.flush(out);
        } else if line.starts_with(b":") {
            // comment
        } else if let Some(rest) = line.strip_prefix(b"event:") {
            self.event = String::from_utf8_lossy(rest).trim().to_owned();
        } else if let Some(rest) = line.strip_prefix(b"data:") {
            let rest = rest.strip_prefix(b" ").unwrap_or(rest);
            self.data_parts.push(rest.to_vec());
        }
    }

    fn flush(&mut self, out: &mut Vec<SseEvent>) {
        if self.event.is_empty() && self.data_parts.is_empty() {
            return;
        }
        out.push(SseEvent {
            event: std::mem::take(&mut self.event),
            data: self.data_parts.join(&b'\n'),
        });
        self.data_parts.clear();
    }
}

/// Reads SSE-formatted bytes and surfaces events as a stream. The stream ends
/// at EOF, on a read error (logged), or when a line exceeds 4 MiB; a pending
/// event is flushed first. Dropping the stream drops the reader.
pub struct SseParser {
    source: BoxStream<'static, io::Result<Bytes>>,
}

impl SseParser {
    /// Wraps an async reader.
    pub fn new<R>(reader: R) -> Self
    where
        R: AsyncRead + Send + Unpin + 'static,
    {
        let source = stream::unfold(reader, |mut reader| async move {
            let mut buf = vec![0u8; READ_CHUNK_BYTES];
            match reader.read(&mut buf).await {
                Ok(0) => None,
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(Bytes::from(buf)), reader))
                }
                Err(err) => Some((Err(err), reader)),
            }
        })
        .boxed();
        Self { source }
    }

    /// Wraps a stream of byte chunks, e.g. a response body.
    pub fn from_chunks<S>(chunks: S) -> Self
    where
        S: futures::Stream<Item = io::Result<Bytes>> + Send + 'static,
    {
        Self {
            source: chunks.boxed(),
        }
    }

    /// Consumes the parser and returns the event stream.
    pub fn events(self) -> BoxStream<'static, SseEvent> {
        struct State {
            source: BoxStream<'static, io::Result<Bytes>>,
            decoder: SseDecoder,
            queue: VecDeque<SseEvent>,
            done: bool,
        }
        let state = State {
            source: self.source,
            decoder: SseDecoder::new(),
            queue: VecDeque::new(),
            done: false,
        };
        stream::unfold(state, |mut st| async move {
            loop {
                if let Some(ev) = st.queue.pop_front() {
                    return Some((ev, st));
                }
                if st.done {
                    return None;
                }
                match st.source.next().await {
                    Some(Ok(chunk)) => st.queue.extend(st.decoder.push(&chunk)),
                    Some(Err(err)) => {
                        tracing::warn!(error = %err, "sse read failed, ending stream");
                        st.queue.extend(st.decoder.finish());
                        st.done = true;
                    }
                    None => {
                        st.queue.extend(st.decoder.finish());
                        st.done = true;
                    }
                }
            }
        })
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use futures::StreamExt;

    use super::*;

    async fn parse(input: &[u8]) -> Vec<SseEvent> {
        SseParser::new(Cursor::new(input.to_vec()))
            .events()
            .collect()
            .await
    }

    #[tokio::test]
    async fn stream() {
        let input = "event: message_start\n\
                     data: {\"id\":\"abc\"}\n\
                     \n\
                     event: content_block_delta\n\
                     data: {\"delta\":{\"text\":\"hello\"}}\n\
                     \n\
                     event: content_block_delta\n\
                     data: {\"delta\":{\"text\":\" world\"}}\n\
                     \n\
                     event: message_stop\n\
                     data: {}\n\
                     \n";
        let got = parse(input.as_bytes()).await;
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].event, "message_start");
        let data: serde_json::Value = serde_json::from_slice(&got[0].data).unwrap();
        assert_eq!(data, serde_json::json!({"id":"abc"}));
        assert_eq!(got[1].event, "content_block_delta");
        assert_eq!(got[3].event, "message_stop");
    }

    #[tokio::test]
    async fn multiline_data() {
        let got = parse(b"event: x\ndata: line1\ndata: line2\n\n").await;
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "x");
        assert_eq!(got[0].data, b"line1\nline2");
    }

    #[tokio::test]
    async fn ignores_comments() {
        let got = parse(b": this is a comment\nevent: ping\ndata: ok\n\n").await;
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].event, "ping");
        assert_eq!(got[0].data, b"ok");
    }

    #[tokio::test]
    async fn edge_cases() {
        type Case<'a> = (&'a str, &'a [u8], Vec<(&'a str, &'a [u8])>);
        let cases: [Case; 6] = [
            ("crlf", b"event: a\r\ndata: b\r\n\r\n", vec![("a", b"b")]),
            (
                "unterminated flushed at eof",
                b"data: tail",
                vec![("", b"tail")],
            ),
            ("no space after data colon", b"data:x\n\n", vec![("", b"x")]),
            (
                "only one space stripped",
                b"data:  x\n\n",
                vec![("", b" x")],
            ),
            ("empty data still emitted", b"data:\n\n", vec![("", b"")]),
            ("blank lines alone emit nothing", b"\n\n: c\n\n", vec![]),
        ];
        for (name, input, want) in cases {
            let got = parse(input).await;
            let got: Vec<(&str, &[u8])> = got
                .iter()
                .map(|e| (e.event.as_str(), e.data.as_slice()))
                .collect();
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn chunk_boundaries_do_not_matter() {
        let input = b"event: a\ndata: one\n\nevent: b\ndata: two\n\n";
        let mut dec = SseDecoder::new();
        let mut got = Vec::new();
        for byte in input {
            got.extend(dec.push(&[*byte]));
        }
        got.extend(dec.finish());
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].event, "b");
        assert_eq!(got[1].data, b"two");
    }

    #[test]
    fn overlong_line_ends_stream_but_flushes_pending() {
        let mut dec = SseDecoder::new();
        let mut got = dec.push(b"data: kept\n");
        got.extend(dec.push(&vec![b'x'; MAX_LINE_BYTES]));
        got.extend(dec.push(b"\ndata: lost\n\n"));
        got.extend(dec.finish());
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].data, b"kept");
    }
}
