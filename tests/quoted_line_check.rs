//! `verify_quoted_lines`: read-only re-check of the quoted before-lines a
//! corrected proposal names, against the current files under the existing read
//! caps. One pair's source line has been edited away; the other has not. The
//! re-check runs under the search ceiling, so a file over the preview ceiling
//! but under the search ceiling still gets a real verdict.

use pi_max::{
    quoted_lines_named_by, verify_quoted_lines, NamedQuote, QuotedLineStatus, SearchMatch,
    MAX_PREVIEW_BYTES,
};

/// One line the disclosure search returned: the read authority.
fn hit(path: &str, line: usize, text: &str) -> SearchMatch {
    SearchMatch {
        relative_path: path.to_string(),
        line_number: line,
        line: text.to_string(),
    }
}

/// One quoted before-line a reply named, with its fenced original and no
/// replacement: the shape a partial suggestion or an unrecognizable quote leaves.
fn quote(path: &str, line: usize, original: &str) -> NamedQuote {
    NamedQuote {
        relative_path: path.to_string(),
        line_number: line,
        original: Some(original.to_string()),
        replacement: None,
    }
}

#[test]
fn an_edited_away_line_is_reported_changed_and_an_untouched_one_still_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("notes.txt"),
        "keep this line\nthe line that will change\n",
    )
    .expect("write fixture");

    // The reply quoted both lines as the search returned them; line 2 has since
    // been edited away on disk. Both locations were disclosed by the search, so
    // both are re-checkable.
    let quotes = vec![
        quote("notes.txt", 1, "keep this line"),
        quote("notes.txt", 2, "the line that will change"),
    ];
    let disclosed = vec![
        hit("notes.txt", 1, "keep this line"),
        hit("notes.txt", 2, "the line that will change"),
    ];
    std::fs::write(
        dir.path().join("notes.txt"),
        "keep this line\na different line now\n",
    )
    .expect("edit the quoted line away");

    let checks = verify_quoted_lines(dir.path(), &quotes, &disclosed);
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0].0, quotes[0]);
    assert_eq!(checks[0].1, QuotedLineStatus::StillMatches);
    assert_eq!(checks[1].0, quotes[1]);
    // The quoted line was edited away after disclosure: the current line no
    // longer equals what the search saw there, so the shift is reported as its
    // own status rather than as a mismatch of the quote.
    assert_eq!(
        checks[1].1,
        QuotedLineStatus::DisclosureDiffers {
            current: "a different line now".to_string()
        }
    );

    // The check is read-only: the file's bytes are untouched.
    assert_eq!(
        std::fs::read(dir.path().join("notes.txt")).expect("file still readable"),
        b"keep this line\na different line now\n"
    );
}

#[test]
fn a_cited_line_the_file_no_longer_holds_and_an_unreadable_file_stay_apart() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("short.txt"), "only one line\n").expect("write fixture");

    let checks = verify_quoted_lines(
        dir.path(),
        &[
            // Line 2 does not exist in the file.
            quote("short.txt", 2, "was here"),
            // A path the reader refuses (escapes nothing, but is missing).
            quote("gone.txt", 1, "was here"),
        ],
        // Both are disclosed, so both are read for; only the file is missing.
        &[
            hit("short.txt", 2, "was here"),
            hit("gone.txt", 1, "was here"),
        ],
    );
    assert_eq!(checks[0].1, QuotedLineStatus::LineMissing);
    // A missing file is unverified, never reported as a wrong quote.
    assert_eq!(checks[1].1, QuotedLineStatus::NotRead);
}

#[test]
fn a_file_over_the_preview_ceiling_still_gets_a_verdict_under_the_search_ceiling() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Over the preview ceiling (48,001 bytes) but well under the search ceiling
    // (1 MiB): the shape of the real file the search disclosed. The re-check
    // must read it under the search cap, not refuse it as over the preview cap.
    let mut text = String::new();
    while text.len() <= MAX_PREVIEW_BYTES {
        text.push_str("filler line\n");
    }
    let quoted = "the quoted line".to_string();
    text.push_str(&quoted);
    text.push('\n');
    let line_number = text.lines().count();
    std::fs::write(dir.path().join("big.txt"), &text).expect("write fixture");

    let checks = verify_quoted_lines(
        dir.path(),
        &[quote("big.txt", line_number, &quoted)],
        &[hit("big.txt", line_number, &quoted)],
    );
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].1, QuotedLineStatus::StillMatches);
    // The check is read-only: the file's bytes are untouched.
    assert_eq!(
        std::fs::read(dir.path().join("big.txt")).expect("read"),
        text.as_bytes()
    );
}

/// The reported failure: only one lead-in wording was recognised. Citations are
/// found by shape alone, so `reads:`, `now reads:`, `before:` and a backticked
/// `path:line` all name a pair, and no English phrase is load-bearing.
#[test]
fn a_citation_is_found_whatever_wording_sits_around_it() {
    let replies = [
        // The shape the first probe found.
        "Quote of the line to change, src/a.rs:3:\n```\nold a\n```\n```\nnew a\n```",
        // The shape that was missed: the lead-in ends in `reads:`.
        "The existing wording assertion at src/b.rs:7 reads:\n```\nold b\n```\n```\nnew b\n```",
        // Another real reply: a backticked location followed by `now reads:`.
        "The existing wording assertion at `src/c.rs:12` now reads:\n```\nold c\n```\n```\nnew c\n```",
        // A guide's wording.
        "See the line before: src/d.rs:4:\n```\nold d\n```\n```\nnew d\n```",
    ];
    for (index, reply) in replies.iter().enumerate() {
        let named = quoted_lines_named_by(reply);
        assert_eq!(named.len(), 1, "reply {index}: {named:?}");
        assert_eq!(named[0].original.as_deref(), Some(REPLIES_ORIGINALS[index]));
    }
    // The locations the four replies cite, in order.
    const REPLIES_ORIGINALS: [&str; 4] = ["old a", "old b", "old c", "old d"];
}

/// The reported failure: with only the replacement fenced, the lone fence was read
/// as the original. A lone fence is refused, so nothing is attributed and the pair
/// is unverified rather than compared against text the reply never quoted as an
/// original.
#[test]
fn a_replacement_only_fence_is_not_read_as_the_original() {
    let reply = "Quote of the line to change, notes.txt:2:\n```\nthe replacement text\n```";
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].relative_path, "notes.txt");
    assert_eq!(named[0].line_number, 2);
    // No original attributed: the lone block is just as likely to be the
    // replacement, and nothing in the shape says which it is.
    assert_eq!(named[0].original, None);

    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("notes.txt"), "one\nthe replacement text\n").expect("fixture");
    let disclosed = vec![hit("notes.txt", 2, "one")];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    assert_eq!(checks[0].1, QuotedLineStatus::NothingQuoted);
    // Unverified, never a match: the file does hold the fenced text at line 2,
    // but nothing here attributes that text as a quoted original.
    assert_ne!(checks[0].1, QuotedLineStatus::StillMatches);
    assert_ne!(
        checks[0].1,
        QuotedLineStatus::Mismatched {
            current: String::new()
        }
    );
}

/// A location the disclosed search results did not include is unverified and, above
/// all, **not read**: a citation the reply invented costs no read, while the same
/// path disclosed by the search is read and reported. The model's text never
/// authorizes a read beyond what the search returned.
#[test]
fn an_undisclosed_location_is_unverified_and_never_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("notes.txt"), "one\ntwo\n").expect("fixture");
    // Only line 1 was disclosed, so line 2 carries no read authority.
    let disclosed = vec![hit("notes.txt", 1, "one")];

    let checks = verify_quoted_lines(
        dir.path(),
        &[quote("notes.txt", 2, "invented text")],
        &disclosed,
    );
    assert_eq!(checks[0].1, QuotedLineStatus::Undisclosed);

    // The same file, disclosed: the reader is reached and gives a real verdict.
    let checks = verify_quoted_lines(
        dir.path(),
        &[quote("notes.txt", 2, "invented text")],
        &[hit("notes.txt", 2, "two")],
    );
    assert_eq!(
        checks[0].1,
        QuotedLineStatus::Mismatched {
            current: "two".to_string()
        }
    );
}

/// A citation whose path is a symlink swapped to a *different* file inside the
/// workspace is unverified, not a verdict about some file the search never
/// disclosed. The search never follows links, so the re-check does not either.
#[cfg(unix)]
#[test]
fn a_symlink_to_a_different_file_is_not_read_through() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("other.txt"), "swapped in\n").expect("fixture");
    // `real.txt` is itself a link to a different file inside the workspace, so a
    // reader that follows links would report on `other.txt` instead.
    std::os::unix::fs::symlink("other.txt", dir.path().join("real.txt")).expect("swap the link");

    // Disclosed under the search's own rules: the search skipped this link, so it
    // was never a hit, but the re-check must still refuse to read through it.
    let checks = verify_quoted_lines(
        dir.path(),
        &[quote("real.txt", 1, "swapped in")],
        &[hit("real.txt", 1, "swapped in")],
    );
    assert_eq!(checks[0].1, QuotedLineStatus::NotRead);

    // A path escaping the root by `..` is refused too, without being read.
    let escaping = verify_quoted_lines(
        dir.path(),
        &[quote("../outside.txt", 1, "secret")],
        &[hit("../outside.txt", 1, "secret")],
    );
    assert_eq!(escaping[0].1, QuotedLineStatus::NotRead);
}

/// The reported false positive: the first citation fenced a replacement only, the
/// second cited a complete before and after. Both were reported as matching
/// originals, because the first citation's fence scan ran past it and borrowed the
/// second citation's blocks. Each citation now owns only the span up to the next
/// citation, so the first stays unverified and only the second is compared.
#[test]
fn a_replacement_only_citation_does_not_borrow_the_next_citations_blocks() {
    let reply = concat!(
        "Quote of the line to change, notes.txt:1:\n",
        "```\nonly the replacement\n```\n",
        "The existing wording assertion at notes.txt:2 reads:\n",
        "```\nthe before line\n```\n",
        "```\nthe after line\n```"
    );
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 2, "{named:?}");
    // The first span holds a lone fence: nothing is attributed as an original.
    assert_eq!(named[0].line_number, 1);
    assert_eq!(named[0].original, None);
    // The second span holds a distinct before and after: the first block is read
    // as the original.
    assert_eq!(named[1].line_number, 2);
    assert_eq!(named[1].original.as_deref(), Some("the before line"));

    // Both locations are disclosed, and the file still holds both lines, so the
    // second pair is a real match while the first is unverified.
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("notes.txt"),
        "the before line\nthe after line\n",
    )
    .expect("fixture");
    let disclosed = vec![
        hit("notes.txt", 1, "the before line"),
        hit("notes.txt", 2, "the after line"),
    ];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    // The first pair is unverified and is never called a match, even though the
    // file happens to hold the replacement at that line.
    assert_eq!(checks[0].1, QuotedLineStatus::NothingQuoted);
    assert_ne!(checks[0].1, QuotedLineStatus::StillMatches);
    // The second pair is compared on its own before line.
    assert_eq!(
        checks[1].1,
        QuotedLineStatus::Mismatched {
            current: "the after line".to_string()
        }
    );
}

/// The reported false confidence: the reply wrote the pair after-before, so the
/// first block is the proposed text, and the file already holds that text at the
/// cited line. Without the order guard the replacement would be read as the quoted
/// original and reported as a confirmed quote. The guard reads the reply's own
/// lead-ins, so nothing is attributed and the pair is unverified - while a pair
/// written before-then-after in the same file is still checked usefully.
#[test]
fn an_after_before_pair_is_unverified_not_a_confirmed_quote() {
    // The after leads: its lead-in marks it as the replacement, so the first block
    // is not a quoted original.
    let reply = concat!(
        "Quote of the line to change, notes.txt:2:\n",
        "after:\n",
        "```\n",
        "the after line\n",
        "```\n",
        "before:\n",
        "```\n",
        "the before line\n",
        "```"
    );
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 1, "{named:?}");
    // Reversed order: no original is attributed, so there is nothing to compare.
    assert_eq!(named[0].line_number, 2);
    assert_eq!(named[0].original, None);

    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("notes.txt"),
        "the before line\nthe after line\n",
    )
    .expect("fixture");
    let disclosed = vec![
        hit("notes.txt", 1, "the before line"),
        hit("notes.txt", 2, "the after line"),
    ];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    // The file does hold the after text at line 2, but that text was never quoted
    // as an original here: unverified, never a match.
    assert_eq!(checks[0].1, QuotedLineStatus::NothingQuoted);
    assert_ne!(checks[0].1, QuotedLineStatus::StillMatches);
    // Nothing was read or written for it: the file's bytes are untouched.
    assert_eq!(
        std::fs::read(dir.path().join("notes.txt")).expect("file still readable"),
        b"the before line\nthe after line\n"
    );

    // A clear pair stays useful: the same wording, written before-then-after, is
    // attributed and gets a real verdict against the same file.
    let ordered = concat!(
        "Quote of the line to change, notes.txt:1:\n",
        "before:\n",
        "```\n",
        "the before line\n",
        "```\n",
        "after:\n",
        "```\n",
        "the after line\n",
        "```"
    );
    let named_ordered = quoted_lines_named_by(ordered);
    assert_eq!(named_ordered.len(), 1, "{named_ordered:?}");
    assert_eq!(
        named_ordered[0].original.as_deref(),
        Some("the before line")
    );
    let checks_ordered = verify_quoted_lines(dir.path(), &named_ordered, &disclosed);
    assert_eq!(checks_ordered[0].1, QuotedLineStatus::StillMatches);
}

/// The reported failure: the reply named its before-line **inline** rather than in a
/// fence - `currently reads `Shortcut one` and would become `New`` - so the span holds no
/// block. Dropping the citation there made the window report "the reply named no quoted
/// before-line", which claims no quotes existed when the truth is only that none could be
/// recognized. The citation is now reported, with nothing attributed, so it comes back
/// unverified. A reply that cites no location at all is still the honest zero case.
#[test]
fn an_inline_citation_is_reported_unverified_not_as_no_quoted_line() {
    let reply =
        "The wording at `docs/guide.md:1` currently reads `Shortcut one` and would become `New`.";
    let named = quoted_lines_named_by(reply);
    // The citation is kept, so the window cannot say the reply named no quoted line.
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0].relative_path, "docs/guide.md");
    assert_eq!(named[0].line_number, 1);
    // Nothing is attributed: the inline text is not a fenced quote, so it is not read
    // as the quoted original and the pair stays unverified.
    assert_eq!(named[0].original, None);

    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("docs")).expect("docs dir");
    std::fs::write(dir.path().join("docs/guide.md"), "Shortcut one\n").expect("fixture");
    let disclosed = vec![hit("docs/guide.md", 1, "Shortcut one")];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    assert_eq!(checks.len(), 1, "{checks:?}");
    // Unverified, never a match: the file does hold the inline text at that line, but
    // nothing here attributes it as a quoted original.
    assert_eq!(checks[0].1, QuotedLineStatus::NothingQuoted);
    assert_ne!(checks[0].1, QuotedLineStatus::StillMatches);
    // Nothing was read for it and nothing was written.
    assert_eq!(
        std::fs::read(dir.path().join("docs/guide.md")).expect("file still readable"),
        b"Shortcut one\n"
    );

    // A nearby case: a clear fenced pair in the same shape still gets a real verdict,
    // so reporting the inline citation does not weaken a useful pair.
    let fenced = "The wording at `docs/guide.md:1`:\n```\nShortcut one\n```\n```\nNew\n```";
    let named_fenced = quoted_lines_named_by(fenced);
    assert_eq!(named_fenced.len(), 1, "{named_fenced:?}");
    assert_eq!(named_fenced[0].original.as_deref(), Some("Shortcut one"));
    let checks_fenced = verify_quoted_lines(dir.path(), &named_fenced, &disclosed);
    assert_eq!(checks_fenced[0].1, QuotedLineStatus::StillMatches);

    // A reply that cites no location at all still names nothing, so the honest zero
    // case survives and is never confused with an unrecognizable inline quote.
    assert!(quoted_lines_named_by("No location was cited in this reply.").is_empty());
}

/// The reported gap: the file changed between the disclosure search and the
/// re-check, and the reply quoted exactly the text the search saw. Comparing only
/// the quote with the current line would leave that shift unreported: the quote and
/// the disclosure agreed, yet the line is no longer what the search saw. The
/// disclosed hit's own line is kept, so a line that has shifted since disclosure
/// comes back `DisclosureDiffers` - a statement about the shift only, proving
/// neither that the quote was invented nor that the change is safe.
#[test]
fn a_line_that_changed_since_disclosure_is_reported_apart_from_the_quote() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("notes.txt"),
        "the line the search saw\nuntouched neighbor\n",
    )
    .expect("write fixture");

    // The reply quoted the line exactly as the disclosure returned it, and both
    // locations were disclosed, so both are re-checkable.
    let quotes = vec![
        quote("notes.txt", 1, "the line the search saw"),
        quote("notes.txt", 2, "untouched neighbor"),
    ];
    let disclosed = vec![
        hit("notes.txt", 1, "the line the search saw"),
        hit("notes.txt", 2, "untouched neighbor"),
    ];

    // After disclosure, the first line changed on disk: the quote still equals the
    // disclosure, but the current line no longer equals what the search saw.
    std::fs::write(
        dir.path().join("notes.txt"),
        "the edited line now\nuntouched neighbor\n",
    )
    .expect("edit after disclosure");

    let checks = verify_quoted_lines(dir.path(), &quotes, &disclosed);
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0].0, quotes[0]);
    assert_eq!(
        checks[0].1,
        QuotedLineStatus::DisclosureDiffers {
            current: "the edited line now".to_string()
        }
    );
    // The shift is not either quote verdict: neither a match nor "does not equal
    // the quote", because the quote matched what the search saw.
    assert_ne!(checks[0].1, QuotedLineStatus::StillMatches);
    assert_ne!(
        checks[0].1,
        QuotedLineStatus::Mismatched {
            current: "the edited line now".to_string()
        }
    );
    // A nearby case in the same file: a quoted line whose disclosed text still
    // equals the current line keeps the plain verdict, unchanged by this status.
    assert_eq!(checks[1].1, QuotedLineStatus::StillMatches);
    // The check is read-only: the file's bytes are untouched.
    assert_eq!(
        std::fs::read(dir.path().join("notes.txt")).expect("file still readable"),
        b"the edited line now\nuntouched neighbor\n"
    );
}

/// A reversed or no-op pair: the citation's span fences two blocks that are the
/// same text, so there is no before to tell from the after. Nothing is attributed,
/// and the pair is unverified rather than a match against the current line.
#[test]
fn a_span_with_no_before_after_distinction_is_never_a_match() {
    // Same text fenced twice: a reversed pair looks exactly like this.
    let reply = concat!(
        "Quote of the line to change, notes.txt:1:\n",
        "```\nthe same line\n```\n",
        "```\nthe same line\n```"
    );
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].original, None);

    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("notes.txt"), "the same line\n").expect("fixture");
    let disclosed = vec![hit("notes.txt", 1, "the same line")];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    assert_eq!(checks[0].1, QuotedLineStatus::NothingQuoted);
    // The file does hold that text, but nothing here attributes it as an original.
    assert_ne!(checks[0].1, QuotedLineStatus::StillMatches);
}

/// The reported gap: a review carrying only the original could not say what the
/// reply would actually replace it with. Each named quote now carries the **single**
/// fenced replacement for its own `path:line`, and an inline reply - the wording sat
/// in prose - carries no replacement at all, so nothing is attributed there either.
#[test]
fn an_inline_reply_carries_no_replacement_while_a_fenced_pair_carries_one() {
    let inline =
        "The wording at `docs/guide.md:1` currently reads `Shortcut one` and would become `New`.";
    let named = quoted_lines_named_by(inline);
    assert_eq!(named.len(), 1, "{named:?}");
    // Nothing fenced: no original and no replacement, so the pair stays unverified.
    assert_eq!(named[0].original, None);
    assert_eq!(named[0].replacement, None);

    // A nearby case: the same location with one fenced pair carries both halves.
    let fenced = "The wording at `docs/guide.md:1`:\n```\nShortcut one\n```\n```\nNew\n```";
    let named_fenced = quoted_lines_named_by(fenced);
    assert_eq!(named_fenced.len(), 1, "{named_fenced:?}");
    assert_eq!(named_fenced[0].original.as_deref(), Some("Shortcut one"));
    assert_eq!(named_fenced[0].replacement.as_deref(), Some("New"));
}

/// The conflicting case the native window showed: two separate citations of the same
/// `docs/guide.md:1`, the same original, different replacements. Each citation bounds
/// its own span, so each alone looks like a complete change - two arrows, two
/// "matching originals", and no way to say which replacement is *the* change. Every
/// citation of a repeatedly cited location with disagreeing replacements now carries
/// `None`, so the window reports no complete change instead. A span holding three
/// blocks is the same problem inside one citation and is refused the same way.
#[test]
fn a_repeatedly_cited_location_with_conflicting_replacements_names_no_change() {
    let reply = concat!(
        "First, the wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nFirst replacement\n```\n",
        "Second, the wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nSecond replacement\n```"
    );
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 2, "{named:?}");
    // Both citations attributed the same original from their own span...
    assert_eq!(named[0].original.as_deref(), Some("Shortcut one"));
    assert_eq!(named[1].original.as_deref(), Some("Shortcut one"));
    // ...but neither replacement is reported: the reply gave two for one location.
    assert_eq!(named[0].replacement, None, "{named:?}");
    assert_eq!(named[1].replacement, None, "{named:?}");

    // The original still gets a real verdict against the disclosed file, so dropping
    // the unclear replacement does not drop the location.
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("docs")).expect("docs dir");
    std::fs::write(dir.path().join("docs/guide.md"), "Shortcut one\n").expect("fixture");
    let disclosed = vec![hit("docs/guide.md", 1, "Shortcut one")];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    assert_eq!(checks[0].1, QuotedLineStatus::StillMatches);
    assert_eq!(checks[1].1, QuotedLineStatus::StillMatches);

    // A nearby case: the same location cited twice with the **same** replacement says
    // nothing conflicting, so the replacement is still reported.
    let agreeing = concat!(
        "First, the wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nThe one replacement\n```\n",
        "Again, the wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nThe one replacement\n```"
    );
    let named_agreeing = quoted_lines_named_by(agreeing);
    assert_eq!(named_agreeing.len(), 2, "{named_agreeing:?}");
    assert_eq!(
        named_agreeing[0].replacement.as_deref(),
        Some("The one replacement")
    );
    assert_eq!(
        named_agreeing[1].replacement.as_deref(),
        Some("The one replacement")
    );

    // Three blocks in one citation's span: two conflicting replacements inside one
    // citation, refused the same way while the original stays attributed.
    let several = concat!(
        "Quote of the line to change, notes.txt:2:\n",
        "```\nthe before line\n```\n",
        "```\nthe first replacement\n```\n",
        "```\nthe second replacement\n```"
    );
    let named_several = quoted_lines_named_by(several);
    assert_eq!(named_several.len(), 1, "{named_several:?}");
    assert_eq!(
        named_several[0].original.as_deref(),
        Some("the before line")
    );
    assert_eq!(named_several[0].replacement, None);
}

/// The reported failure: one exact fenced pair, then a bare reminder naming the same
/// `path:line`. The reminder fenced nothing, so it is not a competing edit - it must
/// not erase the only replacement, and the pair must still be shown once with its
/// change. A repeat that fenced a *different* pair stays a genuine conflict.
#[test]
fn a_bare_reminder_for_the_same_location_does_not_erase_the_one_fenced_pair() {
    let reply = concat!(
        "The wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nShortcut one, expanded\n```\n",
        "Task reminder: also update `docs/guide.md:1` when you make that change.\n"
    );
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 2, "{named:?}");
    // The fenced citation keeps its pair; the reminder attributes nothing.
    assert_eq!(named[0].original.as_deref(), Some("Shortcut one"));
    assert_eq!(
        named[0].replacement.as_deref(),
        Some("Shortcut one, expanded"),
        "the bare reminder erased the only replacement: {named:?}"
    );
    assert_eq!(named[1].original, None);
    assert_eq!(named[1].replacement, None);

    // The pair is still checkable, and the file's bytes are untouched.
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("docs")).expect("docs dir");
    std::fs::write(dir.path().join("docs/guide.md"), "Shortcut one\n").expect("fixture");
    let disclosed = vec![hit("docs/guide.md", 1, "Shortcut one")];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    assert_eq!(checks[0].1, QuotedLineStatus::StillMatches);
    assert_eq!(
        std::fs::read(dir.path().join("docs/guide.md")).expect("read"),
        b"Shortcut one\n"
    );

    // A nearby case: the reminder ordering reversed (reminder first) leaves the pair
    // alone too, and a repeat that fenced a *second, different* pair is still a real
    // conflict that clears the replacement.
    let reminder_first = concat!(
        "Task reminder: also update `docs/guide.md:1`.\n",
        "The wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nShortcut one, expanded\n```"
    );
    let named_first = quoted_lines_named_by(reminder_first);
    assert_eq!(named_first.len(), 2, "{named_first:?}");
    // The reminder came first this time and still cleared nothing.
    assert_eq!(named_first[0].replacement, None);
    assert_eq!(
        named_first[1].replacement.as_deref(),
        Some("Shortcut one, expanded")
    );

    // A lone fence is fenced text, not a reminder: a complete pair followed by an
    // alternative fenced replacement for the same line leaves the choice unresolved,
    // even though no pair can be read from the second span.
    let alternative = concat!(
        "The wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nFirst replacement\n```\n",
        "Or `docs/guide.md:1` this way instead:\n",
        "```\nSecond replacement\n```"
    );
    let named_alternative = quoted_lines_named_by(alternative);
    assert_eq!(named_alternative.len(), 2, "{named_alternative:?}");
    // The second span fenced one block: a competing candidate, so neither replacement
    // is shown as *the* change and the quoted original is still attributed.
    assert_eq!(
        named_alternative[0].original.as_deref(),
        Some("Shortcut one")
    );
    assert_eq!(named_alternative[0].replacement, None);
    assert_eq!(named_alternative[1].replacement, None);

    // A nearby case where the repeat fenced nothing but is worded as a change stays a
    // reminder: an inline alternative with no fence cannot compete with a fenced pair.
    let inline_alternative = concat!(
        "The wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nShortcut one, expanded\n```\n",
        "Reminder only: also consider `docs/guide.md:1` later if needed.\n"
    );
    let named_inline = quoted_lines_named_by(inline_alternative);
    assert_eq!(named_inline.len(), 2, "{named_inline:?}");
    // The reminder trails the pair here, so the fenced pair is still named first and
    // keeps its replacement: an inline alternative with no fence cannot compete.
    assert_eq!(named_inline[0].original.as_deref(), Some("Shortcut one"));
    assert_eq!(
        named_inline[0].replacement.as_deref(),
        Some("Shortcut one, expanded"),
        "the inline reminder erased the only replacement: {named_inline:?}"
    );
    assert_eq!(named_inline[1].original, None);
    assert_eq!(named_inline[1].replacement, None);

    let genuine_conflict = concat!(
        "The wording at `docs/guide.md:1`:\n",
        "```\nShortcut one\n```\n",
        "```\nFirst replacement\n```\n",
        "Task reminder: also try `docs/guide.md:1` this way:\n",
        "```\nShortcut one\n```\n",
        "```\nSecond replacement\n```"
    );
    let named_conflict = quoted_lines_named_by(genuine_conflict);
    assert_eq!(named_conflict.len(), 2, "{named_conflict:?}");
    // Both fenced pairs disagree, so neither is shown as the change.
    assert_eq!(named_conflict[0].replacement, None);
    assert_eq!(named_conflict[1].replacement, None);
    // The quoted original is still attributed and still re-checked.
    assert_eq!(named_conflict[0].original.as_deref(), Some("Shortcut one"));
}

/// A partial suggestion: the replacement fence carries more than one line, so there
/// is no single replacement for that `path:line`. The original is still attributed and
/// the line is still re-checked, but nothing is reported as the change.
#[test]
fn a_partial_suggestion_with_a_multi_line_replacement_names_no_single_replacement() {
    let reply = concat!(
        "Quote of the line to change, notes.txt:3:\n",
        "```\nthe before line\n```\n",
        "```\npart one\npart two\n```"
    );
    let named = quoted_lines_named_by(reply);
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0].original.as_deref(), Some("the before line"));
    // Several candidate lines in one fence: no single replacement is attributed.
    assert_eq!(named[0].replacement, None);

    // The check itself is unchanged: the attributed original still gets a real verdict
    // against the file, and the file's bytes are untouched.
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("notes.txt"), "one\ntwo\nthe before line\n").expect("fixture");
    let disclosed = vec![hit("notes.txt", 3, "the before line")];
    let checks = verify_quoted_lines(dir.path(), &named, &disclosed);
    assert_eq!(checks[0].1, QuotedLineStatus::StillMatches);
    assert_eq!(
        std::fs::read(dir.path().join("notes.txt")).expect("file still readable"),
        b"one\ntwo\nthe before line\n"
    );
}
