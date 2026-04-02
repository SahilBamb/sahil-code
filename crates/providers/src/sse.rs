/// Shared SSE (Server-Sent Events) parser for streaming API responses.
/// Both Anthropic and OpenAI use SSE for streaming, with slightly
/// different framing but the same fundamental protocol.
pub struct SseParser {
    buffer: String,
}

impl SseParser {
    pub fn new() -> Self {
        Self {
            buffer: String::new(),
        }
    }

    /// Push a chunk of bytes from the HTTP response and return any
    /// complete SSE data payloads found.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(chunk);
        self.buffer.push_str(&text);

        let mut payloads = Vec::new();

        loop {
            let sep = if let Some(pos) = self.buffer.find("\n\n") {
                (pos, 2)
            } else if let Some(pos) = self.buffer.find("\r\n\r\n") {
                (pos, 4)
            } else {
                break;
            };

            let frame = self.buffer[..sep.0].to_string();
            self.buffer = self.buffer[sep.0 + sep.1..].to_string();

            for line in frame.lines() {
                if let Some(data) = line.strip_prefix("data: ") {
                    let trimmed = data.trim();
                    if trimmed != "[DONE]" && !trimmed.is_empty() {
                        payloads.push(trimmed.to_string());
                    }
                }
            }
        }

        payloads
    }

    /// Flush remaining buffer contents.
    pub fn finish(&mut self) -> Vec<String> {
        let mut payloads = Vec::new();
        for line in self.buffer.lines() {
            if let Some(data) = line.strip_prefix("data: ") {
                let trimmed = data.trim();
                if trimmed != "[DONE]" && !trimmed.is_empty() {
                    payloads.push(trimmed.to_string());
                }
            }
        }
        self.buffer.clear();
        payloads
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sse_frames() {
        let mut parser = SseParser::new();
        let data = b"data: {\"type\":\"text\"}\n\ndata: {\"type\":\"stop\"}\n\n";
        let payloads = parser.push(data);
        assert_eq!(payloads.len(), 2);
        assert!(payloads[0].contains("text"));
    }

    #[test]
    fn ignores_done_marker() {
        let mut parser = SseParser::new();
        let payloads = parser.push(b"data: [DONE]\n\n");
        assert!(payloads.is_empty());
    }

    #[test]
    fn handles_split_chunks() {
        let mut parser = SseParser::new();
        assert!(parser.push(b"data: {\"a\"").is_empty());
        let payloads = parser.push(b":1}\n\n");
        assert_eq!(payloads.len(), 1);
    }
}
