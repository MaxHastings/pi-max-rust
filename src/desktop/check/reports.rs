//! Observe Cargo diagnostics and libtest reports before the display buffer evicts them.
//! Project code shares this stream. Only process exit determines success.

const MAX_LINE: usize = 4096;

#[derive(Default)]
pub(super) struct Reports {
    line: Vec<u8>,
    skipping: bool,
    counts: Counts,
    diagnostic: Vec<u8>,
}

impl Reports {
    pub fn append(&mut self, bytes: &[u8]) {
        for piece in bytes.split_inclusive(|b| *b == b'\n') {
            // Once an error starts, keep a contiguous, bounded window even
            // across partial, non-UTF8 or oversized lines.
            if !self.diagnostic.is_empty() && !self.counts.announced {
                let room = super::MAX_OUTPUT - self.diagnostic.len();
                self.diagnostic
                    .extend_from_slice(&piece[..piece.len().min(room)]);
            }
            if self.line.len() + piece.len() > MAX_LINE {
                self.skipping = true;
                self.counts.incomplete = true;
            }
            if !self.skipping {
                self.line.extend_from_slice(piece);
            }
            if piece.ends_with(b"\n") {
                if !self.skipping {
                    match std::str::from_utf8(&self.line) {
                        Ok(text) => {
                            self.counts.observe(text.trim());
                            if !self.counts.announced
                                && self.diagnostic.is_empty()
                                && (text.starts_with("error[E")
                                    || (text.starts_with("error: ")
                                        && !text.starts_with("error: test failed")))
                            {
                                self.diagnostic.extend_from_slice(&self.line);
                            }
                        }
                        Err(_) => self.counts.incomplete = true,
                    }
                }
                self.skipping = false;
                self.line.clear();
            }
        }
    }

    // Keep the tail for test failures, even if test output looks like an
    // error. Project-generated text never determines the actual exit status.
    pub fn diagnostic(&self) -> &[u8] {
        if self.counts.announced {
            b""
        } else {
            &self.diagnostic
        }
    }

    pub fn summary(&self, closed: bool, clipped: bool) -> Option<String> {
        const WARNING: &str = "Output included warning lines.";
        let c = &self.counts;
        if !c.announced {
            return c.warning.then(|| WARNING.to_owned());
        }
        let incomplete = !closed || c.incomplete || c.expected.is_some() || !self.line.is_empty();
        let label = if incomplete {
            "Partial output reports"
        } else if clipped {
            "Reported totals including earlier output ·"
        } else {
            "Test output reports"
        };
        let mut text = if c.total.passed + c.total.failed > 0 {
            format!("{label} {}.", c.total.summary())
        } else if incomplete {
            let mut message = String::from("Incomplete test reports. Execution count unknown.");
            if c.total.ignored > 0 {
                message.push_str(&format!(" {} ignored in matched reports.", c.total.ignored));
            }
            message
        } else {
            format!("{label} no executed tests. {} ignored.", c.total.ignored)
        };
        if c.integration > 0 {
            text.push_str(&format!(" {} ran under tests/.", c.integration));
        }
        if c.docs != Totals::default() {
            text.push_str(&format!(
                " Documentation tests included · {}.",
                c.docs.summary()
            ));
        }
        if c.warning {
            text.push(' ');
            text.push_str(WARNING);
        }
        Some(text)
    }
}

#[derive(Default, PartialEq)]
struct Totals {
    passed: u64,
    failed: u64,
    ignored: u64,
}

impl Totals {
    fn add(&mut self, (passed, failed, ignored): (u64, u64, u64)) {
        self.passed += passed;
        self.failed += failed;
        self.ignored += ignored;
    }

    fn summary(&self) -> String {
        format!(
            "{} passed, {} failed, {} ignored",
            self.passed, self.failed, self.ignored
        )
    }
}

#[derive(Default)]
struct Counts {
    expected: Option<u32>,
    in_tests: bool,
    in_docs: bool,
    announced: bool,
    warning: bool,
    incomplete: bool,
    total: Totals,
    docs: Totals,
    integration: u64,
}

impl Counts {
    fn observe(&mut self, line: &str) {
        // Cargo can repeat a diagnostic in its crate summary. Report presence
        // only, without retaining text or claiming a unique diagnostic count.
        self.warning |= line.starts_with("warning: ");
        if line.starts_with("Running ") || line.starts_with("Doc-tests ") {
            self.incomplete |= self.expected.take().is_some();
            self.in_tests = line.starts_with("Running tests/");
            self.in_docs = line.starts_with("Doc-tests ");
        } else if let Some(rest) = line.strip_prefix("running ") {
            self.incomplete |= self.expected.is_some();
            self.expected = rest.split_once(' ').and_then(|(n, kind)| {
                matches!(kind, "test" | "tests")
                    .then(|| n.parse().ok())
                    .flatten()
            });
            // A libtest count is evidence of a suite even if its process
            // exits before reporting results. Cargo's launch line is not.
            self.announced |= self.expected.is_some();
        } else if let Some(result) = line.strip_prefix("test result: ") {
            let integration = std::mem::take(&mut self.in_tests);
            let Some((p, f, i)) = self.expected.take().and_then(|n| parse_result(result, n)) else {
                self.incomplete = true;
                return;
            };
            self.total.add((p, f, i));
            if integration {
                self.integration += p + f;
            }
            // Rustdoc can emit separate result blocks for merged and
            // standalone examples under a single Doc-tests header.
            if self.in_docs {
                self.docs.add((p, f, i));
            }
        }
    }
}

fn parse_result(result: &str, expected: u32) -> Option<(u64, u64, u64)> {
    let summary = result
        .strip_prefix("ok. ")
        .or_else(|| result.strip_prefix("FAILED. "))?;
    let mut fields = summary.split("; ");
    let mut number = |name: &str| {
        fields
            .next()?
            .strip_suffix(name)?
            .parse::<u32>()
            .ok()
            .map(u64::from)
    };
    let (passed, failed, ignored) = (number(" passed")?, number(" failed")?, number(" ignored")?);
    (passed + failed + ignored == u64::from(expected)
        && (failed > 0) == result.starts_with("FAILED. "))
    .then_some((passed, failed, ignored))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reported_tests(text: &str, partial: bool) -> Option<String> {
        let mut reports = Reports::default();
        reports.append(text.as_bytes());
        reports.append(b"\n");
        reports.summary(!partial, false)
    }

    #[test]
    fn reports_warning_lines_once_even_without_test_counts() {
        assert!(reported_tests("warnings disabled: yes\nmessage: warning: nope", false).is_none());
        let mut reports = Reports::default();
        reports.append(b"warn");
        reports.append(b"ing: private detail\r\nwarning: another detail\n");
        assert_eq!(
            reports.summary(true, false).unwrap(),
            "Output included warning lines."
        );
        assert!(reports.diagnostic().is_empty());
    }

    #[test]
    fn reports_only_complete_matching_counts_without_copying_log_text() {
        let text = "Running unittests src/lib.rs\nrunning 3 tests\ntest PRIVATE ... ignored\n\
            test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n\
            Running tests/private.rs (target/debug/deps/private)\nrunning 1 test\n\
            test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\
            Doc-tests private\nrunning 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured";
        assert_eq!(
            reported_tests(text, false).unwrap(),
            "Test output reports 3 passed, 1 failed, 1 ignored. 1 ran under tests/. Documentation tests included · 1 passed, 0 failed, 0 ignored."
        );
        assert!(reported_tests(text, true)
            .unwrap()
            .starts_with("Partial output"));
        for bad in [
            "",
            "Compiling pkg v1.0.0\nerror: could not compile pkg",
            "Running unittests src/lib.rs",
            "running something else",
            "test result: ok. 8 passed; 0 failed; 0 ignored",
        ] {
            assert!(reported_tests(bad, false).is_none());
        }
        for inconsistent in [
            "running 2 tests\ntest result: ok. 1 passed; 0 failed; 0 ignored",
            "running 1 test\ntest result: ok. 0 passed; 1 failed; 0 ignored",
            "running 1 test\ntest result: FAILED. 1 passed; 0 failed; 0 ignored",
            "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored PRIVATE",
        ] {
            assert_eq!(
                reported_tests(inconsistent, false).unwrap(),
                "Incomplete test reports. Execution count unknown."
            );
        }
    }

    #[test]
    fn rustdoc_can_report_several_groups_before_the_next_target() {
        let output = "Doc-tests sample\nrunning 2 tests\n\
            test result: ok. 1 passed; 0 failed; 1 ignored\n\
            running 1 test\ntest result: FAILED. 0 passed; 1 failed; 0 ignored\n\
            Running tests/example.rs\nrunning 1 test\n\
            test result: ok. 1 passed; 0 failed; 0 ignored\n\
            Running unittests src/lib.rs\nrunning 1 test\n\
            test result: ok. 1 passed; 0 failed; 0 ignored";
        let totals = "3 passed, 1 failed, 1 ignored. 1 ran under tests/. Documentation tests included · 1 passed, 1 failed, 1 ignored.";
        assert_eq!(
            reported_tests(output, false).unwrap(),
            format!("Test output reports {totals}")
        );
        let interrupted = format!("{output}\nDoc-tests next\nrunning 8 tests");
        assert_eq!(
            reported_tests(&interrupted, false).unwrap(),
            format!("Partial output reports {totals}")
        );
        let malformed = format!("{interrupted}\ntest result: ok. 1 passed; 0 failed; 0 ignored");
        assert_eq!(
            reported_tests(&malformed, false).unwrap(),
            format!("Partial output reports {totals}")
        );
    }

    #[test]
    fn ignored_examples_are_not_executed_tests() {
        let skipped =
            "Doc-tests example\nrunning 1 test\ntest result: ok. 0 passed; 0 failed; 1 ignored";
        assert_eq!(reported_tests(skipped, false).unwrap(), "Test output reports no executed tests. 1 ignored. Documentation tests included · 0 passed, 0 failed, 1 ignored.");
        assert_eq!(
            reported_tests("Doc-tests example\nrunning 1 test", false).unwrap(),
            "Incomplete test reports. Execution count unknown."
        );
    }

    #[test]
    fn announced_tests_can_end_without_a_result_even_on_a_closed_pipe() {
        let output = "Running unittests src/lib.rs\nrunning 1 test\nerror: test failed, to rerun pass `--lib`";
        for text in [output, "running 10 tests", "running 0 tests"] {
            for partial in [false, true] {
                assert_eq!(
                    reported_tests(text, partial).unwrap(),
                    "Incomplete test reports. Execution count unknown."
                );
            }
        }
    }

    #[test]
    fn distinguishes_empty_reports_from_missing_output_and_mixed_suites() {
        let empty = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored";
        let skipped = "running 1 test\ntest result: ok. 0 passed; 0 failed; 1 ignored";
        let ran = "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored";
        let failed = "running 1 test\ntest result: FAILED. 0 passed; 1 failed; 0 ignored";
        for (report, partial, label, ignored) in [
            (empty, false, "Test output reports", 0),
            (skipped, false, "Test output reports", 1),
        ] {
            assert_eq!(
                reported_tests(report, partial).unwrap(),
                format!("{label} no executed tests. {ignored} ignored.")
            );
        }
        for incomplete in [
            reported_tests(skipped, true),
            reported_tests(&format!("{empty}\nrunning 1 test"), false),
        ] {
            assert!(incomplete.unwrap().contains("Execution count unknown"));
        }
        for executed in [ran, failed] {
            let mixed = format!("{empty}\n{executed}\n{skipped}");
            let summary = reported_tests(&mixed, true).unwrap();
            assert!(summary.starts_with("Partial output reports"));
            assert!(summary.contains("1 ignored"));
            assert!(!summary.contains("no executed tests"));
        }
    }

    #[test]
    fn boundaries_never_double_count_or_expose_partial_lines() {
        let text="Running tests/demo.rs\r\nrunning 2 tests\r\ntest result: FAILED. 1 passed; 1 failed; 0 ignored\r\n";
        for split in 0..text.len() {
            let mut reports = Reports::default();
            reports.append(&text.as_bytes()[..split]);
            let prefix = &text[..split];
            let expected = prefix
                .contains("running 2 tests\r\n")
                .then_some("Incomplete test reports. Execution count unknown.");
            assert_eq!(reports.summary(false, false).as_deref(), expected);
            reports.append(&text.as_bytes()[split..]);
            assert_eq!(
                reports.summary(true, false).unwrap(),
                "Test output reports 1 passed, 1 failed, 0 ignored. 2 ran under tests/."
            );
        }
    }

    #[test]
    fn oversized_lines_and_missing_or_invalid_reports_mark_remaining_counts_partial() {
        let mut reports = Reports::default();
        reports.append(b"running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored\n");
        reports.append(&vec![b'x'; MAX_LINE * 10]);
        assert!(reports.line.len() <= MAX_LINE);
        reports.append(b"running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored\n");
        reports.append(
            b"running 3 tests\ntest result: ok. 4 passed; 0 failed; 0 ignored\nrunning 2 tests\n",
        );
        assert_eq!(
            reports.summary(true, true).unwrap(),
            "Partial output reports 1 passed, 0 failed, 0 ignored."
        );
    }
}
