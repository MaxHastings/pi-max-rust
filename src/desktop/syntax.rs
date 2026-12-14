//! Local parser checks on the exact snapshots in a file review. No workspace
//! access, macro expansion, compiler, command execution or network access.
use serde_json::{json, Value};
use std::ops::RangeInclusive;
use std::path::Path;

pub(super) fn language(file: &str) -> Option<&'static str> {
    match Path::new(file).extension()?.to_str()? {
        "rs" => Some("Rust"),
        "json" => Some("JSON"),
        _ => None,
    }
}

fn diagnostic(language: &str, text: &str) -> Option<String> {
    if language == "JSON" {
        return serde_json::from_str::<Value>(text)
            .err()
            .map(|e| e.to_string());
    }
    syn::parse_file(text).err().map(|error| {
        let pos = error.span().start();
        format!("line {}, column {} — {error}", pos.line, pos.column + 1)
    })
}

pub(super) fn on_parser_stack<T: Send>(parse: impl FnOnce() -> T + Send) -> Result<T, String> {
    // Parsing nested expressions can require more than the UI thread's stack.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn_scoped(scope, parse)
            .map_err(|_| "Could not start the syntax check.")?
            .join()
            .map_err(|_| "The parser could not finish the check.".into())
    })
}

// A task grants the complete file. Keep a focused draft from cutting a
// function in half when there is room. Never use this on manual selections.
pub(super) fn boundary_functions(
    source: &str,
    focus: &RangeInclusive<usize>,
) -> Vec<RangeInclusive<usize>> {
    fn visit(items: &[syn::Item], add: &mut impl FnMut(&syn::Signature, &syn::Block)) {
        for item in items {
            match item {
                syn::Item::Fn(f) => add(&f.sig, &f.block),
                syn::Item::Mod(m) => {
                    if let Some((_, items)) = &m.content {
                        visit(items, add);
                    }
                }
                syn::Item::Trait(t) => {
                    for member in &t.items {
                        if let syn::TraitItem::Fn(m) = member {
                            if let Some(body) = &m.default {
                                add(&m.sig, body);
                            }
                        }
                    }
                }
                syn::Item::Impl(i) => {
                    for member in &i.items {
                        if let syn::ImplItem::Fn(m) = member {
                            add(&m.sig, &m.block);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    on_parser_stack(|| {
        let mut ranges = Vec::new();
        if let Ok(file) = syn::parse_file(source) {
            visit(&file.items, &mut |sig, block| {
                let lines =
                    sig.fn_token.span.start().line..=block.brace_token.span.close().end().line;
                if lines.contains(focus.start()) || lines.contains(focus.end()) {
                    ranges.push(lines);
                }
            });
        }
        ranges
    })
    .unwrap_or_default()
}

pub(super) fn check(file: &str, original: &str, proposed: &str) -> Result<Value, String> {
    let language = language(file).ok_or("Only Rust and JSON have local syntax checks.")?;
    on_parser_stack(|| {
        let before = match diagnostic(language, original) {
            _ if original.is_empty() => "New file.".to_owned(),
            Some(reason) => format!("Original failed to parse. {reason}"),
            None => "Original parsed.".to_owned(),
        };
        match diagnostic(language, proposed) {
            Some(reason) => {
                let message = format!("{language} proposal failed to parse. {reason}");
                json!({"status":format!("{before}\n{message}"),"diagnostic":message})
            }
            None => json!({"status":format!("{before}\n{language} proposal parsed.")}),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_invalid_bodies_do_not_expand_a_draft() {
        let item = "trait T {\n fn required();\n fn provided() {\n }\n}";
        assert!(boundary_functions(item, &(1..=2)).is_empty());
        let methods = boundary_functions(item, &(3..=3));
        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0], 3..=4);
        assert!(boundary_functions("fn broken() {", &(1..=1)).is_empty());
    }

    #[test]
    fn distinguishes_existing_errors_from_proposed_errors() {
        let repaired = check("a.rs", "fn f() {\n let = 1;\n}", "fn f() {}").unwrap();
        let status = repaired["status"].as_str().unwrap();
        assert!(status.contains("Original failed to parse. line 2, column"));
        assert!(status.ends_with("Rust proposal parsed."));
        assert!(repaired.get("diagnostic").is_none());

        let valid = check("a.json", "[]", "[,]").unwrap();
        assert!(valid["status"]
            .as_str()
            .unwrap()
            .starts_with("Original parsed."));
        let both = check("a.json", "[\n,]", "[,]").unwrap();
        let status = both["status"].as_str().unwrap();
        assert!(status.contains("line 2 column"));
        assert!(status.ends_with(both["diagnostic"].as_str().unwrap()));
        assert!(both["diagnostic"]
            .as_str()
            .unwrap()
            .contains("line 1 column"));
        assert!(!both["diagnostic"].as_str().unwrap().contains("line 2"));
    }

    #[test]
    fn compares_snapshots_without_resolving_names_or_expanding_macros() {
        let report = check("a.rs", "fn f() {}", "fn f() {\n let = 1;\n}").unwrap();
        assert!(report["diagnostic"].as_str().unwrap().contains("line 2"));
        let report = check("a.rs", "fn broken(", "fn f() { missing!(); }").unwrap();
        assert!(report["status"]
            .as_str()
            .unwrap()
            .contains("Original failed"));
        assert!(report.get("diagnostic").is_none());
        assert!(check("a.swift", "", "").is_err());
        let report = check("a.json", "{}", "{\"a\":}").unwrap();
        assert!(report["diagnostic"].as_str().unwrap().contains("column"));
        assert!(check("a.json", "{}", "[]")
            .unwrap()
            .get("diagnostic")
            .is_none());
    }
}
