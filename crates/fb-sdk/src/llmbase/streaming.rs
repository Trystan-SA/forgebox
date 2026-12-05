//! Pump from an SSE byte stream to SDK stream events.

use std::collections::VecDeque;

use futures::StreamExt;
use futures::stream::{self, BoxStream};
use tokio::io::AsyncRead;

use super::sse::{SseEvent, SseParser};
use crate::error::{Error, Result};
use crate::provider::{EventStream, StreamEvent, StreamEventType};

/// Converts one raw SSE event into zero or more SDK events. An empty vector
/// skips the event; an error terminates the stream after an error event.
pub type EventMapper = Box<dyn FnMut(SseEvent) -> Result<Vec<StreamEvent>> + Send>;

/// Reads SSE events from `reader`, maps each through `mapper` and yields the
/// results. The stream ends when the reader ends, or the mapper fails, in
/// which case a final `Error` event is yielded first. The pump owns the reader
/// and drops it when the stream ends or is dropped.
pub fn stream_pump<R>(reader: R, mapper: EventMapper) -> EventStream
where
    R: AsyncRead + Send + Unpin + 'static,
{
    pump(SseParser::new(reader).events(), mapper)
}

/// Like [`stream_pump`], over an already built SSE event stream.
pub fn pump(events: BoxStream<'static, SseEvent>, mapper: EventMapper) -> EventStream {
    struct State {
        events: BoxStream<'static, SseEvent>,
        mapper: EventMapper,
        queue: VecDeque<StreamEvent>,
        done: bool,
    }
    let state = State {
        events,
        mapper,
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
            match st.events.next().await {
                None => st.done = true,
                Some(raw) => match (st.mapper)(raw) {
                    Ok(mapped) => st.queue.extend(mapped),
                    Err(err) => {
                        st.done = true;
                        st.queue.push_back(error_event(err));
                    }
                },
            }
        }
    })
    .boxed()
}

fn error_event(err: Error) -> StreamEvent {
    StreamEvent {
        event_type: StreamEventType::Error,
        error: Some(std::sync::Arc::new(err)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use futures::StreamExt;

    use super::*;

    fn delta_mapper() -> EventMapper {
        Box::new(|ev| match ev.event.as_str() {
            "ping" => Ok(vec![]),
            "boom" => Err(Error::other("mapper failed")),
            _ => Ok(vec![StreamEvent {
                event_type: StreamEventType::TextDelta,
                delta: String::from_utf8_lossy(&ev.data).into_owned(),
                ..Default::default()
            }]),
        })
    }

    async fn run(input: &str) -> Vec<StreamEvent> {
        stream_pump(Cursor::new(input.as_bytes().to_vec()), delta_mapper())
            .collect()
            .await
    }

    #[tokio::test]
    async fn forwards_mapped_events_and_skips_empty() {
        let got = run("event: t\ndata: a\n\nevent: ping\ndata: x\n\nevent: t\ndata: b\n\n").await;
        let deltas: Vec<&str> = got.iter().map(|e| e.delta.as_str()).collect();
        assert_eq!(deltas, ["a", "b"]);
    }

    #[tokio::test]
    async fn mapper_error_emits_error_event_then_ends() {
        let got =
            run("event: t\ndata: a\n\nevent: boom\ndata: x\n\nevent: t\ndata: never\n\n").await;
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].event_type, StreamEventType::Error);
        let msg = got[1].error.as_ref().map(ToString::to_string);
        assert_eq!(msg.as_deref(), Some("mapper failed"));
    }

    #[tokio::test]
    async fn empty_input_yields_empty_stream() {
        assert!(run("").await.is_empty());
    }
}
