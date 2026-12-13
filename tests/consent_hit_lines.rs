//! Offline check that the send-consent listing carries exactly the hit lines the
//! excerpt sent to discovery does: every `path:line: text` line shown in the
//! consent window is the same line `excerpt_from_matches` joined for the request,
//! in the same order, with nothing added or dropped. No window is opened and no
//! network is touched, so the check runs offline on any machine with the
//! `macos-review` feature on macOS.

#![cfg(all(feature = "macos-review", target_os = "macos"))]

use pi_max::proposal::excerpt_from_matches;
use pi_max::review::send_consent_texts;
use pi_max::SearchMatch;

/// Pull the hit lines out of the consent panel: the indented lines under the
/// "Hit lines sent," heading, de-indented, stopping at the first line that is not
/// an indented hit. Entry names are indented too, but they appear before the hit
/// heading, so only lines after it are collected.
fn consent_hit_lines(panel: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut in_hits = false;
    for line in panel.lines() {
        if line.starts_with("Hit lines sent,") {
            in_hits = true;
            continue;
        }
        if !in_hits {
            continue;
        }
        match line.strip_prefix("  ") {
            Some(hit) if !hit.is_empty() => lines.push(hit.to_string()),
            _ => break,
        }
    }
    lines
}

#[test]
fn consent_lists_the_same_hit_lines_as_the_excerpt_sent() {
    let matches = vec![
        SearchMatch {
            relative_path: "README.md".into(),
            line_number: 7,
            line: "# Pi-Max".into(),
        },
        SearchMatch {
            relative_path: "src/lib.rs".into(),
            line_number: 42,
            line: "pub fn discover<F>(".into(),
        },
        SearchMatch {
            relative_path: "src/proposal.rs".into(),
            line_number: 497,
            line: "pub fn excerpt_from_matches(matches: &[SearchMatch]) -> Result<String, ProposalError> {".into(),
        },
    ];
    let entries = vec!["Cargo.lock".to_string(), "src".to_string()];

    // The excerpt is exactly what the caller hands to `discover` after consent.
    let excerpt = excerpt_from_matches(&matches).expect("the selection fits");
    let (_headline, panel) = send_consent_texts(
        "https://example.invalid/v1/chat/completions",
        "test-model",
        "the saved direction text\n",
        &entries,
        &matches,
        0,
    );

    let listed = consent_hit_lines(&panel);
    let sent: Vec<&str> = excerpt.lines().collect();
    assert_eq!(
        listed, sent,
        "the consent listing must carry the same path:line: text lines as the excerpt sent"
    );
    // And the listing is neither longer nor shorter than what was sent: one line
    // per match, in order, with nothing else mixed in.
    assert_eq!(listed.len(), matches.len());
    assert_eq!(
        listed.join("\n"),
        excerpt,
        "re-joining the listed lines must rebuild the excerpt exactly"
    );
    for (m, line) in matches.iter().zip(&listed) {
        assert_eq!(
            *line,
            format!("{}:{}: {}", m.relative_path, m.line_number, m.line)
        );
    }
}
