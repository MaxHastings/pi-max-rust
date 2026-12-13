//! Streaming variant for the Mac conversation. Only text deltas reach the UI.
//! A partial stream is never a completed turn, even if it contains a Task line.
use super::*;
use std::io::{BufRead, BufReader, Read};

pub(crate) fn stream(
    url: &str,
    model: &str,
    token: &str,
    prompt: &str,
    json_only: bool,
    mut update: impl FnMut(&str) -> bool,
) -> Result<String, ProposalError> {
    let mut request = request_body(model, prompt);
    request["stream"] = json!(true);
    if json_only {
        request["response_format"] = json!({"type":"json_object"});
    }
    let response = agent()
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("accept", "text/event-stream")
        .send_json(request)
        .map_err(transport_error)?;
    if !response.status().is_success() {
        return Err(sanitize(TRANSPORT_FAILED));
    }
    if !update("") {
        return Err(sanitize(NO_USABLE_REPLY));
    }
    decode(response.into_body().into_reader(), update)
}

fn decode(input: impl Read, mut update: impl FnMut(&str) -> bool) -> Result<String, ProposalError> {
    let bad = || sanitize("The chat stream had an unexpected format. The reply was discarded.");
    let incomplete =
        || sanitize("The stream ended without confirming completion. The reply was discarded.");
    let mut reply = String::new();
    let mut stopped = false;
    let mut reader = BufReader::new(input.take(MAX_RESPONSE_BYTES as u64 + 1));
    let mut size = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|_| sanitize(BODY_UNREADABLE))?;
        if n == 0 {
            return Err(incomplete());
        }
        size += n;
        if size > MAX_RESPONSE_BYTES {
            return Err(sanitize(RESPONSE_TOO_LARGE));
        }
        let line = line.trim_end();
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let data = line.strip_prefix("data:").ok_or_else(bad)?.trim_start();
        if data == "[DONE]" {
            if !stopped {
                return Err(incomplete());
            }
            if reply.chars().all(crate::is_js_whitespace) {
                return Err(sanitize(
                    "The model finished without returning any answer text.",
                ));
            }
            return Ok(reply);
        }
        let event: Value = serde_json::from_str(data).map_err(|_| bad())?;
        if !event["error"].is_null() {
            return Err(sanitize("The provider reported an error during the reply."));
        }
        let choices = event["choices"].as_array().ok_or_else(bad)?;
        if choices.is_empty() && event["usage"].is_object() {
            continue;
        }
        let [choice] = choices.as_slice() else {
            return Err(bad());
        };
        let delta = choice["delta"].as_object().ok_or_else(bad)?;
        if stopped
            || choice["index"] != 0
            || delta.get("role").is_some_and(|role| role != "assistant")
        {
            return Err(bad());
        }
        if asks_for_tool(delta) {
            return Err(sanitize(
                "The model requested a tool instead of a text answer. That request was ignored.",
            ));
        }
        if delta.get("refusal").is_some_and(|v| !v.is_null()) {
            return Err(sanitize(
                "The model returned a refusal. The reply was discarded.",
            ));
        }
        match &choice["finish_reason"] {
            Value::Null => {}
            Value::String(reason) if reason == "stop" => stopped = true,
            Value::String(reason) if reason == "length" => {
                return Err(sanitize(
                    "The model reached its output limit. The incomplete reply was discarded.",
                ));
            }
            _ => {
                return Err(sanitize(
                    "The provider did not report a normal stop. The reply was discarded.",
                ))
            }
        }
        if let Some(content) = delta.get("content").filter(|v| !v.is_null()) {
            let text = content.as_str().ok_or_else(bad)?;
            if !text.is_empty() {
                reply.push_str(text);
                if !update(text) {
                    return Err(bad());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chunk(delta: Value, finish: Value) -> String {
        format!(
            "data: {}\r\n\r\n",
            json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]})
        )
    }
    #[test]
    fn only_answer_deltas_are_visible() {
        let data = [
            chunk(
                json!({"role":"assistant","reasoning_content":"private"}),
                Value::Null,
            ),
            chunk(json!({"content":" Hi"}), Value::Null),
            chunk(json!({"content":" 🌱"}), json!("stop")),
            "data: [DONE]\n".into(),
        ]
        .concat();
        let mut chunks = Vec::new();
        assert_eq!(
            decode(data.as_bytes(), |piece| {
                chunks.push(piece.to_owned());
                true
            })
            .unwrap(),
            " Hi 🌱"
        );
        assert_eq!(chunks, [" Hi", " 🌱"]);
    }
    #[test]
    fn discarded_stream_stops_at_the_next_update() {
        let data = chunk(json!({"content":"first"}), Value::Null)
            + &chunk(json!({"content":"late"}), json!("stop"))
            + "data: [DONE]\n";
        let mut calls = 0;
        assert!(decode(data.as_bytes(), |_| {
            calls += 1;
            false
        })
        .is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn truncated_answer_reports_the_limit_without_exposing_content() {
        let data = chunk(json!({"content":"sensitive"}), json!("length"));
        let message = decode(data.as_bytes(), |_| true).unwrap_err().to_string();
        assert!(message.contains("output limit"));
        assert!(!message.contains("sensitive"));
    }

    #[test]
    fn stream_failures_report_only_observed_conditions() {
        let partial = chunk(json!({"content":"sensitive"}), Value::Null);
        let done = "data: [DONE]\n";
        for (data, detail) in [
            (partial.clone(), "without confirming"),
            (partial + done, "without confirming"),
            (chunk(json!({}), json!("stop")) + done, "without returning"),
            (
                chunk(json!({"refusal":"sensitive"}), Value::Null),
                "refusal",
            ),
            (
                chunk(json!({"tool_calls":["sensitive"]}), Value::Null),
                "requested a tool",
            ),
            (chunk(json!({}), json!("sensitive")), "normal stop"),
            (
                "data: {\"error\":\"sensitive\"}\n".into(),
                "provider reported",
            ),
            ("data: sensitive\n".into(), "unexpected format"),
        ] {
            let message = decode(data.as_bytes(), |_| true).unwrap_err().to_string();
            assert!(message.contains(detail), "{message}");
            assert!(!message.contains("sensitive"));
        }
    }

    #[test]
    fn incomplete_oversized_and_tool_streams_fail_closed() {
        let start = chunk(json!({"content":"partial"}), Value::Null);
        for tail in [
            String::new(),
            "data: [DONE]\n".into(),
            chunk(json!({}), json!("stop")),
            chunk(json!({"tool_calls":[{}]}), json!("stop")) + "data: [DONE]\n",
            chunk(json!({}), json!("length")) + "data: [DONE]\n",
            ":".repeat(MAX_RESPONSE_BYTES),
        ] {
            assert!(decode(format!("{start}{tail}").as_bytes(), |_| true).is_err());
        }
    }
}
