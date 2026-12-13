//! Local parser checks on the exact snapshots in a file review. No workspace
//! access, macro expansion, compiler, command execution or network access.
use serde_json::{json, Value};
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

pub(super) fn check(file: &str, original: &str, proposed: &str) -> Result<Value, String> {
    let language = language(file).ok_or("Only Rust and JSON have local syntax checks.")?;
    // Parsing nested expressions can require more than the UI thread's stack.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(128 * 1024 * 1024)
            .spawn_scoped(scope, || {
                let before = match diagnostic(language, original) {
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
            .map_err(|_| "Could not start the syntax check.")?
            .join()
            .map_err(|_| "The parser could not finish the check.".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
