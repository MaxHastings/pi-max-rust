//! Optional OpenAI-compatible chat transport, behind the `chat` feature.
//!
//! Without the feature this module does not exist and the crate has no network
//! stack. With it, a caller who already trusts an endpoint can hand a live
//! completion to [`crate::discover`] as the `complete` callback:
//!
//! ```no_run
//! use std::path::Path;
//! use pi_max::ProposalError;
//!
//! fn main() -> Result<(), ProposalError> {
//!     let proposal = pi_max::build(
//!         Path::new("/tmp/pi-max-data"),
//!         Path::new("/tmp/some-project"),
//!         |prompt| {
//!             pi_max::chat::complete(
//!                 "https://chat.example.com/v1/chat/completions",
//!                 "some-model",
//!                 "caller-supplied-token",
//!                 prompt,
//!             )
//!         },
//!     )?;
//!     // Discovery and approval are unchanged; only the transport is new.
//!     let _ = proposal.draft();
//!     Ok(())
//! }
//! ```
//!
//! # Trusted network boundary
//!
//! The caller owns the trust decision: the URL is the caller's, it is used
//! exactly as given, and TLS verification is left to it and to the bundled webpki
//! roots. The token is borrowed for one call, sent only as an `Authorization`
//! header to that exact URL, never written to disk, never logged, and no type
//! here carries it in [`std::fmt::Debug`]. The request is a single POST with no
//! redirects, no retries and no proxy, finite timeouts and a bounded response.
//!
//! Each call sends exactly one user message with the prompt verbatim, plus
//! `reasoning_effort: "low"` and `max_tokens: 1800` (3,600 for streamed drafts,
//! up to 6,000 for an iterative draft recovering from a provider output cutoff).
//! The reply is accepted only
//! when it is a completed `stop` assistant text message. Every failure is a
//! sanitized [`ProposalError::Completion`] carrying no URL, no token, no raw body
//! and no prompt.

#[cfg(all(feature = "desktop", target_os = "macos"))]
pub(crate) mod stream;

use std::time::Duration;

use serde_json::{json, Value};

use crate::proposal::ProposalError;

/// Largest response body accepted, in bytes. A larger body is rejected unread,
/// so a broken or hostile endpoint cannot grow memory without bound.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// Total budget for one request, including the response body.
pub(crate) const TOTAL_TIMEOUT: Duration = Duration::from_secs(60);

/// Budget for establishing the connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// One user message, low reasoning effort, bounded token budget.
fn request_body(model: &str, prompt: &str) -> Value {
    json!({
        "model": model,
        "messages": [{ "role": "user", "content": prompt }],
        "reasoning_effort": "low",
        "max_tokens": 1_800,
        "stream": false,
    })
}

/// Send one prompt and return the assistant text, with no prompt parsing.
///
/// `url` must be the caller's trusted full `chat/completions` URL and `token` a
/// bearer token the caller is willing to send there. Anything that is not a
/// completed `stop` assistant text reply fails closed with a sanitized
/// [`ProposalError::Completion`].
pub fn complete(
    url: &str,
    model: &str,
    token: &str,
    prompt: &str,
) -> Result<String, ProposalError> {
    let response = agent()
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("accept", "application/json")
        .send_json(request_body(model, prompt))
        .map_err(transport_error)?;
    response_text(response.status().as_u16(), &read_bounded(response)?)
}

/// Pull the assistant text out of a completion reply.
///
/// Accepts only a 2xx reply carrying no error field, exactly one choice whose
/// `finish_reason` is `stop` and whose assistant message carries non-empty
/// text. Invalid, truncated, tool-shaped or empty replies fail closed, and the
/// raw body is never included in the error.
fn response_text(status: u16, body: &[u8]) -> Result<String, ProposalError> {
    if !(200..300).contains(&status) {
        return Err(sanitize(TRANSPORT_FAILED));
    }
    let text = std::str::from_utf8(body).map_err(|_| sanitize(NO_USABLE_REPLY))?;
    let parsed: Value = serde_json::from_str(text.trim()).map_err(|_| sanitize(NO_USABLE_REPLY))?;
    // A reported error fails closed even when the choices look valid; a null
    // error field is ordinary "nothing went wrong" metadata.
    if !parsed.get("error").is_none_or(Value::is_null) {
        return Err(sanitize(NO_USABLE_REPLY));
    }
    let choices = parsed
        .get("choices")
        .and_then(Value::as_array)
        .ok_or_else(|| sanitize(NO_USABLE_REPLY))?;
    // Exactly one candidate: several means the reply is not a single answer.
    if choices.len() != 1 || choices[0].get("finish_reason").and_then(Value::as_str) != Some("stop")
    {
        return Err(sanitize(NO_USABLE_REPLY));
    }
    let message = choices[0]
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(|| sanitize(NO_USABLE_REPLY))?;
    // An assistant text turn only, and never a turn that asked for a tool.
    if message.get("role").and_then(Value::as_str) != Some("assistant")
        || asks_for_tool(message)
        || message.get("refusal").is_some_and(|value| !value.is_null())
    {
        return Err(sanitize(NO_USABLE_REPLY));
    }
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| sanitize(NO_USABLE_REPLY))?;
    // Blank by JavaScript whitespace rules, so U+FEFF counts as empty too.
    if content.is_empty() || content.chars().all(crate::is_js_whitespace) {
        return Err(sanitize(NO_USABLE_REPLY));
    }
    Ok(content.to_owned())
}

/// A turn that asked for a tool, so the reply is never plain assistant text. An
/// omitted field and a null field are normal; `tool_calls` accepts an empty
/// array, while the legacy `function_call` accepts only an object, so an empty
/// array there is malformed rather than an empty tool request.
fn asks_for_tool(message: &serde_json::Map<String, Value>) -> bool {
    let tool_calls = match message.get("tool_calls") {
        None | Some(Value::Null) => false,
        Some(Value::Array(values)) => !values.is_empty(),
        Some(_) => true,
    };
    let function_call = match message.get("function_call") {
        None | Some(Value::Null) => false,
        Some(_) => true,
    };
    tool_calls || function_call
}

/// Fallible bounded read: an over-budget body is reported, never truncated.
fn read_bounded(response: ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, ProposalError> {
    let body = response.into_body();
    if body
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(sanitize(RESPONSE_TOO_LARGE));
    }
    // One extra byte of budget so an over-budget body is detected rather than
    // silently accepted as if it were complete.
    let bytes = body
        .into_with_config()
        .limit(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_vec()
        .map_err(|err| match err {
            ureq::Error::Timeout(_) => sanitize(TIMED_OUT),
            _ => sanitize(BODY_UNREADABLE),
        })?;
    // A body can come back one budget byte over the limit without a read error,
    // so the real byte count is the gate. This also covers chunked bodies, which
    // carry no Content-Length.
    within_limit(&bytes)?;
    Ok(bytes)
}

/// A body over [`MAX_RESPONSE_BYTES`] is rejected; a body of exactly the limit
/// passes.
fn within_limit(bytes: &[u8]) -> Result<(), ProposalError> {
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(sanitize(RESPONSE_TOO_LARGE));
    }
    Ok(())
}

/// One agent per call: no pooling, no state kept between turns, no proxy and no
/// redirect to follow.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .proxy(None)
        .http_status_as_error(true)
        .timeout_global(Some(TOTAL_TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .build()
        .new_agent()
}

const TRANSPORT_FAILED: &str = "The chat request failed.";
const TIMED_OUT: &str = "The chat request timed out.";
const RESPONSE_TOO_LARGE: &str = "The chat response was too large.";
const BODY_UNREADABLE: &str = "The chat response could not be read.";
const NO_USABLE_REPLY: &str = "The chat reply was not a completed text answer.";

fn sanitize(message: &'static str) -> ProposalError {
    ProposalError::Completion(message.to_owned())
}

/// Map a transport failure to a message with no URL, token, body or prompt.
fn transport_error(err: ureq::Error) -> ProposalError {
    match err {
        ureq::Error::Timeout(_) => sanitize(TIMED_OUT),
        _ => sanitize(TRANSPORT_FAILED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(content: &str) -> String {
        json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": content}}]}).to_string()
    }

    #[test]
    fn request_is_one_user_message_with_bounded_settings() {
        let value = request_body("test-model", "exact prompt\n");
        assert_eq!(value["model"], json!("test-model"));
        assert_eq!(value["reasoning_effort"], json!("low"));
        assert_eq!(value["max_tokens"], json!(1800));
        assert_eq!(value["stream"], json!(false));
        let messages = value["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], json!("user"));
        // The prompt is sent verbatim, not rewritten or truncated.
        assert_eq!(messages[0]["content"], json!("exact prompt\n"));
    }

    #[test]
    fn completed_stop_text_reply_is_accepted() {
        assert_eq!(
            response_text(200, reply("Task: run tests").as_bytes()).unwrap(),
            "Task: run tests"
        );
        // The accepted text is the reply verbatim; trimming stays in discovery.
        assert_eq!(
            response_text(200, reply(" Task: run tests\n").as_bytes()).unwrap(),
            " Task: run tests\n"
        );
        // Omitted tool_calls, a null one and an empty array are all normal.
        for tool_calls in [json!(null), json!([])] {
            let value = json!({"choices": [{"finish_reason": "stop", "message": {
                "role": "assistant", "content": "hi", "tool_calls": tool_calls, "logprobs": null}}]});
            assert_eq!(
                response_text(200, value.to_string().as_bytes()).unwrap(),
                "hi"
            );
        }
        // Valid null metadata around a good reply stays accepted.
        let value = json!({
            "id": "chatcmpl-1",
            "object": "chat.completion",
            "error": null,
            "usage": null,
            "choices": [{
                "index": 0,
                "finish_reason": "stop",
                "logprobs": null,
                "message": {"role": "assistant", "content": "hi", "refusal": null},
            }],
        });
        assert_eq!(
            response_text(200, value.to_string().as_bytes()).unwrap(),
            "hi"
        );
    }

    #[test]
    fn top_level_error_fails_closed_even_with_valid_choices() {
        let mut value: Value = serde_json::from_str(&reply("Task: run tests")).unwrap();
        value["error"] = json!({"message": "nope", "type": "server_error", "code": null});
        assert!(response_text(200, value.to_string().as_bytes()).is_err());

        // A null error field is ordinary metadata, not a reported error.
        let mut value: Value = serde_json::from_str(&reply("Task: run tests")).unwrap();
        value["error"] = json!(null);
        assert_eq!(
            response_text(200, value.to_string().as_bytes()).unwrap(),
            "Task: run tests"
        );
    }

    #[test]
    fn malformed_function_call_shapes_fail_closed() {
        // Only tool_calls accepts an empty array; function_call does not.
        for function_call in [
            json!([]),
            json!({}),
            json!({"name": "run"}),
            json!("run"),
            json!(0),
        ] {
            let value = json!({"choices": [{"finish_reason": "stop", "message": {
                "role": "assistant", "content": "hi", "function_call": function_call}}]});
            assert!(
                response_text(200, value.to_string().as_bytes()).is_err(),
                "{function_call}"
            );
        }
        // An omitted field, a null field and an empty tool_calls array stay normal.
        let value = json!({"choices": [{"finish_reason": "stop", "message": {
            "role": "assistant", "content": "hi", "function_call": null, "tool_calls": []}}]});
        assert_eq!(
            response_text(200, value.to_string().as_bytes()).unwrap(),
            "hi"
        );
    }

    #[test]
    fn content_of_only_js_whitespace_is_rejected() {
        for whitespace in ["\u{feff}", "\u{3000}\u{a0}", "\u{2028}", " ", "\t\r\n"] {
            assert!(
                response_text(200, reply(whitespace).as_bytes()).is_err(),
                "{whitespace:?}"
            );
        }
        // Real text next to JavaScript whitespace is still a reply.
        assert_eq!(
            response_text(200, reply("\u{feff}hi\u{3000}").as_bytes()).unwrap(),
            "\u{feff}hi\u{3000}"
        );
    }

    #[test]
    fn bodies_over_the_limit_are_rejected_and_the_limit_itself_passes() {
        within_limit(&vec![b'x'; MAX_RESPONSE_BYTES]).unwrap();
        assert!(within_limit(&vec![b'x'; MAX_RESPONSE_BYTES + 1]).is_err());
        assert!(within_limit(&vec![b'x'; MAX_RESPONSE_BYTES + 1024]).is_err());
    }

    #[test]
    fn invalid_truncated_tool_and_empty_replies_fail_closed() {
        let mut cases: Vec<String> = vec![
            // Not JSON at all, and truncated JSON.
            String::new(),
            "not json".to_owned(),
            "{\"choices\": ".to_owned(),
            "{\"choices\": [{\"finish_reason\": \"stop\", \"message\": {\"content\": \"x\"}}]"
                .to_owned(),
            // Wrong shapes.
            "[]".to_owned(),
            "{}".to_owned(),
            r#"{"error": {"message": "nope"}}"#.to_owned(),
        ];
        cases.extend([
            // Not stopped, or stopped for another reason.
            json!({"choices": [{"finish_reason": "length", "message": {"role": "assistant", "content": "x"}}]}).to_string(),
            json!({"choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant", "content": "x"}}]}).to_string(),
            json!({"choices": [{"message": {"role": "assistant", "content": "x"}}]}).to_string(),
            // Tool-shaped turns and a missing or non-assistant role.
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "x", "tool_calls": [{"id": "1"}]}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "x", "tool_calls": "run"}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "x", "function_call": {"name": "run"}}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "tool", "content": "x"}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"content": "x"}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant"}}]}).to_string(),
            // Empty text, and a refusal.
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": null}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "  \n"}}]}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "x", "refusal": "no"}}]}).to_string(),
            // Zero or several candidates.
            json!({"choices": []}).to_string(),
            json!({"choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "a"}}, {"finish_reason": "stop", "message": {"role": "assistant", "content": "b"}}]}).to_string(),
        ]);
        for case in &cases {
            assert!(response_text(200, case.as_bytes()).is_err(), "{case}");
        }
        for status in [100, 301, 400, 401, 429, 500] {
            assert!(
                response_text(status, reply("Task: run tests").as_bytes()).is_err(),
                "{status}"
            );
        }
    }

    #[test]
    fn completion_errors_carry_no_url_token_body_or_prompt() {
        let error =
            response_text(200, r#"{"error":{"message":"secret leaked"}}"#.as_bytes()).unwrap_err();
        let text = format!("{error} {error:?}");
        for secret in ["secret", "chat.example.com", "Bearer"] {
            assert!(!text.contains(secret), "{text}");
        }
        // Transport failures are sanitized too.
        let mapped = transport_error(ureq::Error::BadUri(
            "https://chat.example.com/v1/chat/completions".to_owned(),
        ));
        assert!(!format!("{mapped}").contains("chat.example.com"));
        let timed_out = transport_error(ureq::Error::Timeout(ureq::Timeout::Connect));
        assert!(!format!("{timed_out}").contains("chat.example.com"));
    }

    #[test]
    fn agent_settings_are_bounded_and_use_no_proxy_or_redirects() {
        let agent = agent();
        let config = agent.config();
        assert_eq!(config.max_redirects(), 0);
        assert!(config.proxy().is_none());
        assert_eq!(config.timeouts().global, Some(TOTAL_TIMEOUT));
        assert_eq!(config.timeouts().connect, Some(CONNECT_TIMEOUT));
    }
}
