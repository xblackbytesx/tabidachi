//! A server-sent events reader for the agents' streams: bytes in, events
//! out, lines split across chunks (and UTF-8 split across chunks) handled.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

#[derive(Default)]
pub struct Parser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    id: Option<String>,
}

/// A single line longer than this ends the stream as broken.
pub const MAX_LINE: usize = 4 * 1024 * 1024;

impl Parser {
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Event>, String> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(n) = self.buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=n).collect();
            let line = String::from_utf8_lossy(&line[..line.len() - 1]);
            let line = line.strip_suffix('\r').unwrap_or(&line);
            self.line(line, &mut out);
        }
        if self.buf.len() > MAX_LINE {
            return Err("The agent sent a line too long to read.".into());
        }
        Ok(out)
    }

    /// What is left when the stream ends without a closing blank line.
    pub fn finish(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).into_owned();
            self.line(rest.trim_end_matches('\r'), &mut out);
        }
        self.line("", &mut out);
        out
    }

    fn line(&mut self, line: &str, out: &mut Vec<Event>) {
        if line.is_empty() {
            if !self.data.is_empty() || self.event.is_some() {
                out.push(Event { event: self.event.take(), data: self.data.join("\n"), id: self.id.clone() });
                self.data.clear();
            }
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "data" => self.data.push(value.to_string()),
            "event" => self.event = Some(value.to_string()),
            "id" => self.id = Some(value.to_string()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_survive_any_split() {
        let text = "event: message.delta\nid: 4\ndata: {\"delta\":\"Kyō\"}\n\n: keepalive\n\ndata: a\ndata: b\n\ndata: [DONE]\n\n";
        let whole = Parser::default().push(text.as_bytes()).unwrap();
        assert_eq!(whole.len(), 3);
        assert_eq!(whole[0].event.as_deref(), Some("message.delta"));
        assert_eq!(whole[0].id.as_deref(), Some("4"));
        assert_eq!(whole[1].data, "a\nb");
        for cut in 1..text.len() {
            let b = text.as_bytes();
            let mut p = Parser::default();
            let mut got = p.push(&b[..cut]).unwrap();
            got.extend(p.push(&b[cut..]).unwrap());
            got.extend(p.finish());
            assert_eq!(got, whole, "cut at {cut}");
        }
    }
}
