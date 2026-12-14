//! Explicit local read. Keep only headings or declaration names and line numbers.
//! No project code, procedural macros, imports or linked documents are evaluated.
use crate::{read_under_search_cap, MAX_EXCERPT_LENGTH};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use std::path::Path;
use syn::{Ident, Item};

pub(super) fn preview(root: &Path, name: &str) -> Result<String, String> {
    let file = Path::new(name);
    if name.chars().any(char::is_control)
        || name
            .split('/')
            .any(|part| matches!(part, "" | "." | ".." | ".git"))
    {
        return Err("Enter a project-relative file path.".into());
    }
    let rust = match file.extension().and_then(|ext| ext.to_str()) {
        Some("rs") => true,
        Some("md" | "markdown") => false,
        _ => return Err("Choose a Markdown or Rust file.".into()),
    };
    let text = read_under_search_cap(root, file).map_err(|e| e.to_string())?;
    let mut lines = Vec::new();
    if rust {
        let parsed = syn::parse_file(&text)
            .map_err(|_| "Cannot parse this Rust file. No outline was added.")?;
        declarations(&parsed.items, &mut lines);
    } else {
        headings(&text, &mut lines);
    }
    if lines.is_empty() {
        return Err("No supported headings or declarations found.".into());
    }
    let result = format!(
        "Local outline of {name} (untrusted, line numbers only with titles or names):\n{}",
        lines.join("\n")
    );
    if result.encode_utf16().count() > MAX_EXCERPT_LENGTH {
        return Err("Outline too large. Choose a smaller file.".into());
    }
    Ok(result)
}

fn headings(text: &str, lines: &mut Vec<String>) {
    let mut heading = None;
    let mut offsets = text.match_indices('\n').map(|(i, _)| i).peekable();
    let mut number = 1;
    for (event, range) in Parser::new(text).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { .. }) => {
                while offsets.next_if(|i| *i < range.start).is_some() {
                    number += 1;
                }
                heading = Some(String::new());
            }
            Event::Text(part) | Event::Code(part) => {
                if let Some(title) = heading.as_mut() {
                    title.push_str(&part)
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(title) = heading.as_mut() {
                    title.push(' ')
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(title) = heading.take().filter(|s| !s.trim().is_empty()) {
                    lines.push(format!("{number}: {title}"));
                }
            }
            _ => {}
        }
    }
}

fn declaration(kind: &str, id: &Ident) -> String {
    format!("{}: {kind} {id}", id.span().start().line)
}

fn method_declaration(owner: &Ident, id: &Ident) -> String {
    format!("{}: fn {owner}::{id}", id.span().start().line)
}

pub(super) fn declarations(items: &[Item], lines: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Fn(f) => {
                let kind = if f.attrs.iter().any(|attr| attr.path().is_ident("test")) {
                    "#[test] fn"
                } else {
                    "fn"
                };
                lines.push(declaration(kind, &f.sig.ident))
            }
            Item::Mod(m) => {
                lines.push(declaration("mod", &m.ident));
                if let Some((_, nested)) = &m.content {
                    declarations(nested, lines);
                }
            }
            Item::Impl(block) => {
                let owner = match &*block.self_ty {
                    syn::Type::Path(path) => {
                        path.path.segments.last().map(|segment| &segment.ident)
                    }
                    _ => None,
                };
                if let Some(ident) = owner {
                    lines.push(declaration("impl", ident));
                }
                for method in &block.items {
                    if let syn::ImplItem::Fn(m) = method {
                        match owner {
                            Some(owner) => lines.push(method_declaration(owner, &m.sig.ident)),
                            None => lines.push(declaration("fn", &m.sig.ident)),
                        }
                    }
                }
            }
            Item::Struct(s) => lines.push(declaration("struct", &s.ident)),
            Item::Enum(e) => lines.push(declaration("enum", &e.ident)),
            Item::Trait(t) => {
                lines.push(declaration("trait", &t.ident));
                for method in &t.items {
                    if let syn::TraitItem::Fn(m) = method {
                        lines.push(method_declaration(&t.ident, &m.sig.ident));
                    }
                }
            }
            Item::Type(t) => lines.push(declaration("type", &t.ident)),
            Item::Const(c) => lines.push(declaration("const", &c.ident)),
            Item::Static(s) => lines.push(declaration("static", &s.ident)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn only_titles_and_names_are_extracted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("notes.md"),
            "# [Title](secret)\nsecret\n~~~\n# secret\n~~~\n## Another",
        )
        .unwrap();
        let md = preview(root, "notes.md").unwrap();
        assert!(md.ends_with("1: Title\n6: Another"), "{md}");
        assert!(!md.contains("secret"));
        fs::write(root.join("a.rs"),"pub struct A;\nimpl A { fn go(&self){ secret(); } }\n#[test]\nfn works(){ let _ = \"secret\"; }").unwrap();
        let rs = preview(root, "a.rs").unwrap();
        assert!(
            rs.ends_with("1: struct A\n2: impl A\n2: fn A::go\n4: #[test] fn works"),
            "{rs}"
        );
        assert!(!rs.contains("secret"));
    }
    #[test]
    fn refuses_unrelated_or_oversized_input() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("huge.md"),
            "#".repeat(crate::MAX_SEARCH_FILE_BYTES),
        )
        .unwrap();
        fs::write(root.join("bad.rs"), "fn secret(").unwrap();
        std::os::unix::fs::symlink(root.join("bad.rs"), root.join("link.md")).unwrap();
        for name in [
            "../read.md",
            "/read.md",
            ".git/read.md",
            "link.md",
            "bad.rs",
            "huge.md",
            "env.txt",
            "x\ny.md",
        ] {
            assert!(preview(root, name).is_err(), "{name}");
        }
    }

    #[test]
    fn methods_are_disambiguated_by_owner_type() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("same.rs"),
            "struct A;\nstruct B;\nimpl A { fn go(&self) {} }\nimpl B { fn go(&self) {} }\n",
        )
        .unwrap();
        let outline = preview(root, "same.rs").unwrap();
        assert!(
            outline.ends_with(
                "1: struct A\n2: struct B\n3: impl A\n3: fn A::go\n4: impl B\n4: fn B::go"
            ),
            "{outline}"
        );
    }

    #[test]
    fn multiline_impls_keep_the_type_name_line() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("multi.rs"),
            "struct A;\nimpl\n    A\n{\n    fn go(&self) {}\n}\n",
        )
        .unwrap();
        let outline = preview(root, "multi.rs").unwrap();
        assert!(
            outline.ends_with("1: struct A\n3: impl A\n5: fn A::go"),
            "{outline}"
        );
    }

    #[test]
    fn trait_methods_are_listed_as_trait_method() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("tr.rs"),
            "trait T {\n    fn required(&self);\n\n    fn provided(&self) { default_help(); }\n}",
        )
        .unwrap();
        let outline = preview(root, "tr.rs").unwrap();
        assert!(
            outline.ends_with("1: trait T\n2: fn T::required\n4: fn T::provided"),
            "{outline}"
        );
    }
}
