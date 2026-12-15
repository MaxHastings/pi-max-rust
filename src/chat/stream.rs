//! Streaming variant for the Mac conversation. Only text deltas reach the UI.
//! A partial stream is never a completed turn, even if it contains a Task line.
use super::*;
use std::io::{BufRead, BufReader, Read};

// Only a provider finish reason can signal truncation. Never infer it
// from provider text, a displayed message or a partial stream.
#[derive(Debug)]
pub(crate) enum Failure {
    OutputLimit,
    // A broken response stream or a recognized server failure. An explicit
    // grant is still required before the caller may repeat a request.
    Interrupted(String),
    Stopped(String),
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        Self::Stopped(error)
    }
}

impl From<&str> for Failure {
    fn from(error: &str) -> Self {
        Self::Stopped(error.to_owned())
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutputLimit => super::sanitize(
                "The model reached its output limit. The incomplete reply was discarded.",
            )
            .fmt(f),
            Self::Stopped(error) | Self::Interrupted(error) => f.write_str(error),
        }
    }
}

fn interrupted(message: &'static str) -> Failure {
    Failure::Interrupted(super::sanitize(message).to_string())
}

fn failure(message: &'static str) -> Failure {
    Failure::Stopped(super::sanitize(message).to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Text,
    Json,
    Draft,
    DraftAfterCutoff,
}

fn streaming_request(model: &str, prompt: &str, reply: Reply) -> Value {
    let mut request = request_body(model, prompt);
    request["stream"] = json!(true);
    match reply {
        Reply::Json => request["response_format"] = json!({"type":"json_object"}),
        // A draft can include several replacements and regression tests.
        Reply::Draft => request["max_tokens"] = json!(3600),
        // Only an explicit length finish in an iterative task can raise
        // the ceiling. Byte, request and timeout limits stay unchanged.
        Reply::DraftAfterCutoff => request["max_tokens"] = json!(6000),
        Reply::Text => {}
    }
    request
}

pub(crate) fn stream(
    url: &str,
    model: &str,
    token: &str,
    prompt: &str,
    reply: Reply,
    mut update: impl FnMut(&str) -> bool,
) -> Result<String, Failure> {
    let request = streaming_request(model, prompt, reply);
    let response = agent()
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("accept", "text/event-stream")
        .send_json(request)
        .map_err(|error| Failure::Stopped(transport_error(error).to_string()))?;
    if !response.status().is_success() {
        return Err(failure(TRANSPORT_FAILED));
    }
    if !update("") {
        return Err(failure(NO_USABLE_REPLY));
    }
    decode(response.into_body().into_reader(), update)
}

// The provider may echo private prompts or credentials in any field. Only
// use known categories to select local copy. A specific code takes priority
// over a broader type (for example, quota versus rate limiting).
fn provider_error(error: &Value) -> Failure {
    let category = if error["code"].is_null() {
        &error["type"]
    } else {
        &error["code"]
    };
    // An unknown or conflicting tag must not opt a request into recovery.
    let server =
        |tag: &Value| matches!(tag.as_str(), Some("server_error" | "internal_server_error"));
    if server(category) && (error["type"].is_null() || server(&error["type"])) {
        return interrupted("The provider reported a server error during the reply.");
    }
    failure(match category.as_str() {
        Some("context_length_exceeded") =>
            "The provider reported a context limit. Shorten the request or include less source before retrying.",
        Some("rate_limit_exceeded" | "rate_limit_error") =>
            "The provider reported a rate limit. Wait before retrying the same request.",
        Some("insufficient_quota") =>
            "The provider reported insufficient quota. Check account limits before retrying.",
        Some("authentication_error" | "invalid_api_key") =>
            "The provider reported an authentication failure. Check the connection settings before retrying.",
        Some("overloaded_error" | "server_overloaded") =>
            "The provider reported overload. Retrying later may help.",
        _ => "The provider reported an error during the reply. The cause is unknown. Review the request before deciding whether to retry.",
    })
}

// Streaming repeats metadata per token. Bound that overhead separately
// while keeping the existing cap on each event and on all visible text.
const MAX_STREAM_BYTES: usize = 4 * MAX_RESPONSE_BYTES;

fn decode(input: impl Read, mut update: impl FnMut(&str) -> bool) -> Result<String, Failure> {
    let bad = || failure("The chat stream had an unexpected format. The reply was discarded.");
    let incomplete =
        || interrupted("The stream ended without confirming completion. The reply was discarded.");
    let mut reply = String::new();
    let mut stopped = false;
    let mut reader = BufReader::new(input.take(MAX_STREAM_BYTES as u64 + 1));
    let mut size = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take(MAX_RESPONSE_BYTES as u64 + 1)
            .read_line(&mut line)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::InvalidData => failure(BODY_UNREADABLE),
                std::io::ErrorKind::TimedOut => interrupted(TIMED_OUT),
                _ if matches!(
                    e.get_ref()
                        .and_then(|inner| inner.downcast_ref::<ureq::Error>()),
                    Some(ureq::Error::Timeout(_))
                ) =>
                {
                    interrupted(TIMED_OUT)
                }
                _ => interrupted(BODY_UNREADABLE),
            })?;
        if n == 0 {
            return Err(incomplete());
        }
        size += n;
        if n > MAX_RESPONSE_BYTES || size > MAX_STREAM_BYTES {
            return Err(failure(
                "The provider’s event stream exceeded the size limit. The reply was discarded.",
            ));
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
                return Err(failure(
                    "The model finished without returning any answer text.",
                ));
            }
            return Ok(reply);
        }
        let event: Value = serde_json::from_str(data).map_err(|_| bad())?;
        if !event["error"].is_null() {
            return Err(provider_error(&event["error"]));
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
            return Err(failure(
                "The model requested a tool instead of a text answer. That request was ignored.",
            ));
        }
        if delta.get("refusal").is_some_and(|v| !v.is_null()) {
            return Err(failure(
                "The model returned a refusal. The reply was discarded.",
            ));
        }
        match &choice["finish_reason"] {
            Value::Null => {}
            Value::String(reason) if reason == "stop" => stopped = true,
            Value::String(reason) if reason == "length" => {
                return Err(Failure::OutputLimit);
            }
            _ => {
                return Err(failure(
                    "The provider did not report a normal stop. The reply was discarded.",
                ))
            }
        }
        if let Some(content) = delta.get("content").filter(|v| !v.is_null()) {
            let text = content.as_str().ok_or_else(bad)?;
            if !text.is_empty() {
                if reply.len() + text.len() > MAX_RESPONSE_BYTES {
                    return Err(failure(RESPONSE_TOO_LARGE));
                }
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
    #[test]
    fn draft_requests_reserve_space_for_larger_edits() {
        for (reply, limit) in [
            (Reply::Text, 1800),
            (Reply::Json, 1800),
            (Reply::Draft, 3600),
            (Reply::DraftAfterCutoff, 6000),
        ] {
            let request = streaming_request("model", "question", reply);
            assert_eq!(request["max_tokens"], limit);
            assert_eq!(
                request.get("response_format").is_some(),
                reply == Reply::Json
            );
            assert_eq!(request["stream"], true);
        }
    }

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
        let error = decode(data.as_bytes(), |_| true).unwrap_err();
        assert!(matches!(error, Failure::OutputLimit));
        let message = error.to_string();
        assert!(message.contains("output limit"));
        assert!(!message.contains("sensitive"));
    }

    #[test]
    fn provider_errors_only_select_local_guidance_and_never_complete_a_turn() {
        for (error, expected) in [
            (
                json!({"code":"context_length_exceeded","message":"private"}),
                "Shorten",
            ),
            (json!({"type":"rate_limit_error"}), "Wait"),
            (
                json!({"type":"rate_limit_error","code":"insufficient_quota"}),
                "quota",
            ),
            (json!({"type":"authentication_error"}), "authentication"),
            (json!({"code":"server_overloaded"}), "overload"),
            (
                json!({"message":"context_length_exceeded private"}),
                "unknown",
            ),
            (
                json!({"type":"rate_limit_error","code":"private"}),
                "unknown",
            ),
            (json!({"type":["private"]}), "unknown"),
            (json!("private"), "unknown"),
        ] {
            let data = chunk(json!({"content":"partial"}), Value::Null)
                + &format!(
                    "data: {}\n\ndata: [DONE]\n",
                    json!({"error":error,"id":"private"})
                );
            let mut shown = String::new();
            let failure = decode(data.as_bytes(), |part| {
                shown.push_str(part);
                true
            })
            .unwrap_err()
            .to_string();
            assert_eq!(shown, "partial");
            assert!(failure.contains(expected), "{failure}");
            assert!(!failure.contains("private") && !failure.contains("partial"));
        }
    }

    #[test]
    fn only_interrupted_delivery_or_recognized_server_faults_can_repeat() {
        let partial = chunk(json!({"content":"discard"}), Value::Null);
        let retryable = |data: &str| {
            matches!(
                decode(data.as_bytes(), |_| true),
                Err(Failure::Interrupted(_))
            )
        };
        assert!(retryable(&partial));
        for (event, eligible) in [
            (json!({"type":"server_error","code":null}), true),
            (json!({"code":"internal_server_error"}), true),
            (
                json!({"type":"server_error","code":"rate_limit_error"}),
                false,
            ),
            (
                json!({"type":"invalid_api_key","code":"server_error"}),
                false,
            ),
            (json!({"type":42,"code":"server_error"}), false),
            (json!({"message":"server_error"}), false),
            (json!({"code":"context_length_exceeded"}), false),
        ] {
            assert_eq!(
                retryable(&format!("{partial}data: {}\n", json!({"error":event}))),
                eligible
            );
        }
        assert!(!retryable(&chunk(json!({"refusal":"no"}), Value::Null)));
        assert!(!retryable(&chunk(
            json!({"tool_calls":[{"index":0}]}),
            Value::Null
        )));
        assert!(!retryable(&chunk(json!({}), json!("length"))));
    }

    #[test]
    fn a_timed_out_stream_is_distinct_from_an_unknown_read_failure() {
        struct Broken(std::io::ErrorKind);
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(self.0, "sensitive details"))
            }
        }
        for (kind, label) in [
            (std::io::ErrorKind::TimedOut, TIMED_OUT),
            (std::io::ErrorKind::Other, BODY_UNREADABLE),
        ] {
            let failure = decode(Broken(kind), |_| true).unwrap_err();
            assert!(matches!(failure, Failure::Interrupted(_)));
            assert_eq!(failure.to_string(), sanitize(label).to_string());
        }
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
    fn a_long_draft_stream_can_carry_more_metadata_than_text() {
        // A provider can send one event per token, repeating identifiers
        // and other fields thousands of times for a small patch.
        let part = chunk(
            json!({"content":"x", "ignored":"m".repeat(160)}),
            Value::Null,
        );
        let events = part.repeat(6000);
        assert!(events.len() > MAX_RESPONSE_BYTES);
        let end = chunk(json!({}), json!("stop")) + "data: [DONE]\n";
        let data = events.clone() + &end;
        let mut shown = 0;
        let reply = decode(data.as_bytes(), |s| {
            shown += s.len();
            true
        })
        .unwrap();
        assert_eq!(shown, 6000);
        assert_eq!(reply, "x".repeat(6000));
        let cut = events + &chunk(json!({}), json!("length"));
        assert!(matches!(
            decode(cut.as_bytes(), |_| true),
            Err(Failure::OutputLimit)
        ));
    }

    #[test]
    fn stream_limits_are_independent_and_do_not_forward_overflow() {
        let end = chunk(json!({}), json!("stop")) + "data: [DONE]\n";
        let comment = ":".repeat(MAX_RESPONSE_BYTES) + "\n";
        let many = (":".repeat(1023) + "\n").repeat(MAX_STREAM_BYTES / 1024);
        for prefix in [comment, many] {
            let valid = chunk(json!({"content":"late"}), Value::Null);
            let data = prefix + &valid + &end;
            let err = decode(data.as_bytes(), |s| panic!("unexpected text {s}")).unwrap_err();
            assert!(err.to_string().contains("event stream"));
        }
        let half = chunk(
            json!({"content":"a".repeat(MAX_RESPONSE_BYTES / 2)}),
            Value::Null,
        );
        let at_limit = half.repeat(2);
        let complete = at_limit.clone() + &end;
        assert_eq!(
            decode(complete.as_bytes(), |_| true).unwrap().len(),
            MAX_RESPONSE_BYTES
        );
        let overflow = at_limit + &chunk(json!({"content":"x"}), Value::Null) + &end;
        let mut shown = 0;
        let err = decode(overflow.as_bytes(), |s| {
            shown += s.len();
            true
        })
        .unwrap_err();
        assert!(err.to_string().contains(RESPONSE_TOO_LARGE));
        assert_eq!(shown, MAX_RESPONSE_BYTES);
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
