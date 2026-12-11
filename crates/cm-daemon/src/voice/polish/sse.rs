//! Server-sent events, read from chunks as they arrive: `event:` and `data:` lines (several
//! `data:` lines joined by newlines), comments and other fields skipped, an empty line ending
//! each event. Line ends may be `\n`, `\r\n` or `\r`.

/// The most one event may hold before the stream counts as broken.
const MAX_EVENT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Event {
    /// Empty when the event named none.
    pub(crate) name: String,
    pub(crate) data: String,
}

#[derive(Debug, thiserror::Error)]
#[error("an event of the stream is larger than allowed")]
pub(crate) struct TooLarge;

#[derive(Default)]
pub(crate) struct Parser {
    line: Vec<u8>,
    /// A `\r` ended the last line; a `\n` right after it belongs to it.
    after_cr: bool,
    name: String,
    data: String,
    has_data: bool,
}

impl Parser {
    /// The events `chunk` completes.
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<Vec<Event>, TooLarge> {
        let mut events = Vec::new();
        for &byte in chunk {
            if self.after_cr {
                self.after_cr = false;
                if byte == b'\n' {
                    continue;
                }
            }
            match byte {
                b'\n' | b'\r' => {
                    self.after_cr = byte == b'\r';
                    if let Some(event) = self.line_ended() {
                        events.push(event);
                    }
                }
                _ => {
                    self.line.push(byte);
                    if self.line.len() + self.data.len() > MAX_EVENT_BYTES {
                        return Err(TooLarge);
                    }
                }
            }
        }
        Ok(events)
    }

    /// What is left when the stream ends without a last empty line.
    pub(crate) fn finish(&mut self) -> Option<Event> {
        if !self.line.is_empty() {
            let _ = self.line_ended();
        }
        self.dispatch()
    }

    fn line_ended(&mut self) -> Option<Event> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            return self.dispatch();
        }
        let line = String::from_utf8_lossy(&line);
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match field {
            "event" => value.clone_into(&mut self.name),
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<Event> {
        let name = std::mem::take(&mut self.name);
        if !self.has_data {
            return None;
        }
        self.has_data = false;
        Some(Event {
            name,
            data: std::mem::take(&mut self.data),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(chunks: &[&[u8]]) -> Vec<Event> {
        let mut parser = Parser::default();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(parser.push(chunk).unwrap());
        }
        events.extend(parser.finish());
        events
    }

    fn event(name: &str, data: &str) -> Event {
        Event {
            name: name.to_owned(),
            data: data.to_owned(),
        }
    }

    #[test]
    fn reads_events_split_anywhere() {
        let stream = b"event: message_start\ndata: {\"a\":1}\n\n: ping\n\ndata: [DONE]\n\n";
        let whole = all(&[stream]);
        assert_eq!(
            whole,
            [event("message_start", "{\"a\":1}"), event("", "[DONE]")]
        );
        let bytes: Vec<&[u8]> = stream.chunks(1).collect();
        assert_eq!(all(&bytes), whole);
    }

    #[test]
    fn joins_data_lines_and_accepts_every_line_end() {
        assert_eq!(
            all(&[b"data:one\r\ndata: two\r\n\r\ndata:three\rdata:four\r\r"]),
            [event("", "one\ntwo"), event("", "three\nfour")]
        );
        assert_eq!(
            all(&[b"data: tail without blank line"]),
            [event("", "tail without blank line")]
        );
        assert_eq!(all(&[b"id: 7\nretry: 10\n\n"]), []);
    }

    #[test]
    fn refuses_an_endless_event() {
        let mut parser = Parser::default();
        let line = vec![b'x'; MAX_EVENT_BYTES + 1];
        assert!(parser.push(&line).is_err());
    }
}
