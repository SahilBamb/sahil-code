use serde::Deserialize;
use serde_json::{json, Value};

use crate::{Tool, ToolOutput, ToolSpec};

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: "web_fetch",
        description: "Fetch the contents of a URL via HTTP GET. Returns the response body as text. Useful for reading documentation, APIs, or raw file content from the web.",
        parameters: json!({
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "The URL to fetch"
                },
                "timeout": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Timeout in seconds (default: 15)"
                },
                "max_length": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Maximum response length in characters (default: 50000)"
                }
            },
            "required": ["url"],
            "additionalProperties": false
        }),
    }
}

#[derive(Debug, Deserialize)]
struct Input {
    url: String,
    timeout: Option<u64>,
    max_length: Option<usize>,
}

pub fn execute(input: &Value) -> Result<String, String> {
    let input: Input = serde_json::from_value(input.clone()).map_err(|e| e.to_string())?;
    let timeout_secs = input.timeout.unwrap_or(15);
    let max_length = input.max_length.unwrap_or(50_000);

    let rt = tokio::runtime::Handle::try_current();

    let body = if let Ok(_handle) = rt {
        std::thread::scope(|s| {
            s.spawn(|| {
                let new_rt = tokio::runtime::Runtime::new()
                    .map_err(|e| format!("failed to create runtime: {e}"))?;
                new_rt.block_on(fetch_url(&input.url, timeout_secs))
            })
            .join()
            .map_err(|_| "fetch thread panicked".to_string())?
        })?
    } else {
        let rt = tokio::runtime::Runtime::new()
            .map_err(|e| format!("failed to create runtime: {e}"))?;
        rt.block_on(fetch_url(&input.url, timeout_secs))?
    };

    let truncated = body.len() > max_length;
    let content: String = body.chars().take(max_length).collect();

    let result = json!({
        "url": input.url,
        "length": content.len(),
        "truncated": truncated,
        "content": content
    });

    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

async fn fetch_url(url: &str, timeout_secs: u64) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))?;

    let response = client
        .get(url)
        .header("User-Agent", "claw/0.1")
        .send()
        .await
        .map_err(|e| format!("HTTP request failed: {e}"))?;

    let status = response.status().as_u16();
    if status >= 400 {
        return Err(format!("HTTP {status} for {url}"));
    }

    response
        .text()
        .await
        .map_err(|e| format!("failed to read response body: {e}"))
}

pub struct WebFetchTool;

impl Tool for WebFetchTool {
    fn spec(&self) -> ToolSpec {
        spec()
    }

    fn execute(&self, input: &Value) -> Result<ToolOutput, String> {
        execute(input).map(|content| ToolOutput::text(content))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_has_correct_name() {
        let s = spec();
        assert_eq!(s.name, "web_fetch");
    }
}
