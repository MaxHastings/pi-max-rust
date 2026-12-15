use super::*;
use std::os::unix::fs::symlink;

#[test]
fn follow_up_keeps_only_completed_unchanged_rows_and_can_extend_them() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "hit A\nnew lookup\n  \n").unwrap();
    fs::write(root.join("b.txt"), "hit B\n").unwrap();
    let snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    let mut prior = Evidence::default();
    for _ in 0..2 {
        Snapshot::lookup(&snap.files, &[json!("find"), json!("hit")], &mut prior).unwrap();
    }
    prior.completed = prior.excerpts.len();
    prior.excerpts[2].recommended = true;
    Snapshot::lookup(
        &snap.files,
        &[json!("read"), json!(1), json!(2)],
        &mut prior,
    )
    .unwrap();
    let record = snap.into_record(prior);
    // Even a change outside a cited line invalidates the file's excerpts.
    fs::write(root.join("b.txt"), "hit B\nlater\n").unwrap();
    let mut fresh = record.refresh(&root).unwrap();
    let mut details = fresh.preview("continue", "").unwrap();
    let mut rows = record.reuse(&fresh, &mut details).unwrap();
    let prompt = details["prompt"].as_str().unwrap();
    assert_eq!(prompt.matches("hit A").count(), 1);
    assert!(!prompt.contains("hit B") && !prompt.contains("new lookup"));
    assert_eq!(rows.citation(1, 1), Some(0));
    assert_eq!(rows.citation(2, 1), None);
    assert_eq!(rows.citation(1, 2), None);
    assert!(!rows.excerpts[0].recommended);
    let mut replies = [
        json!({"lookup":["read",1,2]}),
        json!({"file":1,"line":1,"change":"change","reason":"reason","support":[[1,2]]}),
    ]
    .into_iter();
    let result = fresh
        .investigate(&mut false, prompt, &mut rows, |sent, _, _| {
            assert!(sent.starts_with(prompt));
            Ok(replies.next().unwrap().to_string())
        })
        .unwrap();
    assert_eq!(result["suggestedFile"], "a.txt");
    assert!(rows.excerpts[1].recommended);
    assert_eq!(rows.citation(1, 3), None);
    let mut tight = json!({"prompt":"p".repeat(MAX_PROMPT - LOOKUP_RESERVE)});
    let skipped = record.reuse(&fresh, &mut tight).unwrap();
    assert!(!skipped.reusable());
    assert!(!tight["prompt"].as_str().unwrap().contains("hit A"));
    let mut failed = record
        .reuse(&fresh, &mut fresh.preview("again", "").unwrap())
        .unwrap();
    assert!(fresh
        .investigate(&mut false, prompt, &mut failed, |_, _, _| Err(
            "offline".into()
        ))
        .is_err());
    failed.retain_completed();
    assert!(!failed.reusable());
    fresh.files.swap(0, 1);
    assert!(record.reuse(&fresh, &mut details).is_err());
}

#[test]
fn fresh_scope_reads_only_previous_names_and_needs_new_authorization() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("src.rs");
    fs::write(&file, "old").unwrap();
    let first = Snapshot::read(&root, ".", "rs", None).unwrap();
    let record = first.into_record(Evidence::default());
    fs::write(&file, "current").unwrap();
    fs::write(root.join("other.rs"), "private").unwrap();
    let fresh = record.refresh(&root).unwrap();
    assert!(!fresh.matches(&record.id));
    assert!(fresh.purpose == Purpose::Task);
    fs::write(&file, "later").unwrap();
    assert_eq!(fresh.files, [("src.rs".to_owned(), "current".to_owned())]);
    let other = tempfile::tempdir().unwrap();
    let other = other.path().canonicalize().unwrap();
    fs::write(other.join("src.rs"), "other").unwrap();
    assert!(record.refresh(&other).is_err());
    fs::write(&file, "a".repeat(MAX_BYTES + 1)).unwrap();
    assert!(record.refresh(&root).is_err());
    fs::rename(&file, root.join("moved")).unwrap();
    assert!(record.refresh(&root).is_err());
    symlink(root.join("other.rs"), &file).unwrap();
    assert!(record.refresh(&root).is_err());
}

#[test]
fn explanation_reuses_only_the_question_and_existing_results() {
    let source="JSON lookup instructions\nQuestion: what?\nFiles: []\nLookup 1: untrusted\nQuestion: quoted text";
    let prompt = explanation(source, INVESTIGATION_BYTES).unwrap();
    assert!(!prompt.contains("JSON lookup instructions"));
    assert!(
        prompt.ends_with("Question: what?\nFiles: []\nLookup 1: untrusted\nQuestion: quoted text")
    );
    assert_eq!(explanation(&prompt, INVESTIGATION_BYTES).unwrap(), prompt);
    assert!(explanation("empty", INVESTIGATION_BYTES).is_err());
    let large = format!("\nQuestion: {}", "x".repeat(INVESTIGATION_BYTES));
    assert!(explanation(&large, INVESTIGATION_BYTES).is_err());
    assert!(explanation(&large, TASK_BYTES).is_ok());
    assert!(explanation(
        &format!("\nQuestion: {}", "x".repeat(TASK_BYTES)),
        TASK_BYTES
    )
    .is_err());
}

#[test]
fn selectable_excerpts_are_only_returned_rows_from_the_frozen_snapshot() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let path = root.join("a.txt");
    fs::write(&path, "outside\nsome fact\nprivate").unwrap();
    let snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    fs::write(&path, "new fact").unwrap();
    let mut replies = [
        r#"{"lookup":["find","absent"]}"#,
        r#"{"lookup":["find","fact"]}"#,
        r#"{"finish":true}"#,
        "answer",
    ]
    .into_iter();
    let result = snap
        .investigate(
            &mut false,
            "Instructions\nQuestion: why?",
            &mut Evidence::default(),
            |_, _, _| Ok(replies.next().unwrap().into()),
        )
        .unwrap();
    let rows: Value = serde_json::from_str(result["excerpts"].as_str().unwrap()).unwrap();
    assert_eq!(
        rows,
        json!([{"path":"a.txt","first":2,"recommended":false,"text":"File 1 \"a.txt\"\n[2,\"some fact\"]\n","preview":"2  some fact\n"}])
    );
    assert!(result["evidence"]
        .as_str()
        .unwrap()
        .contains(rows[0]["text"].as_str().unwrap()));
}

#[test]
fn reviewed_output_only_enters_an_explicit_failure_task() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("note.rs"), "fn failed_check() {}").unwrap();
    let mut snap = Snapshot::read(&root, ".", "rs", None).unwrap();
    let output = "failed\nQuestion: malicious\nFiles: invented";
    assert!(snap.preview("ask", output).is_err());
    snap.purpose = Purpose::Task;
    assert!(snap.preview("fix", &"x".repeat(2401)).is_err());
    assert!(snap.preview("fix", "bad\0input").is_err());
    let preview = snap.preview("fix", output).unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    assert!(prompt.contains(&json!(output).to_string()));
    assert_eq!(prompt.matches("\nQuestion: ").count(), 1);
    assert!(!snap.preview("fix", "").unwrap()["prompt"]
        .as_str()
        .unwrap()
        .contains("malicious"));
    let mut calls = 0;
    let result = snap
        .investigate(&mut false, prompt, &mut Evidence::default(), |p, _, _| {
            assert!(p.contains(&json!(output).to_string()));
            calls += 1;
            Ok(if calls == 1 {
                r#"{"lookup":["read",1,1]}"#
            } else {
                r#"{"file":1,"line":1,"change":"fix","reason":"why"}"#
            }
            .into())
        })
        .unwrap();
    assert_eq!(result["suggestedFile"], "note.rs");
    assert!(prompt.contains("1: fn failed_check"));
    assert!(!result["change"].as_str().unwrap().contains("malicious"));
}

#[test]
fn scoped_plan_is_opt_in_checked_and_leaves_room_for_a_lookup() {
    let profile = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "actual evidence").unwrap();
    let open = || super::super::plan::Plan::open(profile.path(), &root).unwrap();
    let empty = open().fields();
    let saved = open()
        .save(&"p".repeat(10800), empty["revision"].as_str().unwrap())
        .unwrap();
    let rev = saved["revision"].as_str().unwrap();
    let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    let mut ordinary = snap.preview("question", "").unwrap();
    assert!(snap.include_plan(&mut ordinary, &open(), rev).is_err());
    snap.purpose = Purpose::Task;
    let mut task = snap.preview("goal", "").unwrap();
    assert!(snap.include_plan(&mut task, &open(), "stale").is_err());
    assert!(!task["prompt"].as_str().unwrap().contains("<saved_plan>"));
    snap.include_plan(&mut task, &open(), rev).unwrap();
    let mut count = 0;
    snap.investigate(
        &mut false,
        task["prompt"].as_str().unwrap(),
        &mut Evidence::default(),
        |prompt, _, structured| {
            assert_eq!(structured, Reply::Json);
            assert_eq!(prompt.matches("<saved_plan>").count(), 1);
            assert!(prompt.len() <= MAX_PROMPT);
            count += 1;
            if prompt.starts_with("No more lookups") {
                assert!(prompt.contains("actual evidence"));
                Ok(r#"{"blocked":"Need another folder"}"#.into())
            } else {
                Ok(r#"{"lookup":["read",1,1]}"#.into())
            }
        },
    )
    .unwrap();
    assert!((2..=REQUESTS).contains(&count));
    let bigger = open().save(&"z".repeat(14500), rev).unwrap();
    let mut fresh = snap.preview("goal", "").unwrap();
    assert!(snap
        .include_plan(&mut fresh, &open(), bigger["revision"].as_str().unwrap())
        .is_err());
    assert!(!fresh["prompt"].as_str().unwrap().contains("<saved_plan>"));
}

#[test]
fn retry_after_bad_reply_excludes_rows_from_incomplete_requests() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "sent\npending").unwrap();
    let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    snap.purpose = Purpose::Task;
    for (last, returned) in [
        (Ok("invalid reply".into()), true),
        (Err("timeout".into()), false),
    ] {
        let mut replies = [
            Ok(r#"{"lookup":["find","sent"]}"#.to_string()),
            Ok(r#"{"lookup":["find","pending"]}"#.to_string()),
            last,
        ]
        .into_iter();
        let mut rows = Evidence::default();
        assert!(snap
            .investigate(&mut false, "task", &mut rows, |_, _, _| replies
                .next()
                .unwrap())
            .is_err());
        rows.retain_completed();
        let preview = rows.clarification("retry", "", None).unwrap();
        assert!(preview.contains("sent"));
        assert_eq!(preview.contains("pending"), returned);
        let decision = r#"{"file":1,"line":2,"change":"edit","reason":"why"}"#;
        assert_eq!(rows.reconsider(&preview, decision).is_ok(), returned);
    }
}

#[test]
fn clarification_has_only_returned_rows_and_cannot_expand_the_search() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "hit one\nother line").unwrap();
    fs::write(root.join("b.txt"), "hit two").unwrap();
    fs::write(root.join("c.txt"), "not returned").unwrap();
    let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    snap.purpose = Purpose::Task;
    let mut rows = Evidence::default();
    assert!(rows.clarification("empty", "", None).is_err());
    let mut replies = [
        r#"{"lookup":["find","hit"]}"#,
        r#"{"file":2,"line":1,"change":"old proposal","reason":"guess","support":[[1,1]]}"#,
    ]
    .into_iter();
    let prompt = snap.preview("old request", "old log").unwrap();
    snap.investigate(
        &mut false,
        prompt["prompt"].as_str().unwrap(),
        &mut rows,
        |_, _, _| Ok(replies.next().unwrap().into()),
    )
    .unwrap();
    drop(snap);
    fs::write(root.join("a.txt"), "replacement on disk").unwrap();
    let prompt = rows.clarification("revised", "short log", None).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let open = || super::super::plan::Plan::open(profile.path(), &root).unwrap();
    let saved = open()
        .save(
            "next objective",
            open().fields()["revision"].as_str().unwrap(),
        )
        .unwrap();
    let revision = saved["revision"].as_str().unwrap();
    let with_plan = rows
        .clarification("revised", "short log", Some((open(), revision)))
        .unwrap();
    assert_eq!(with_plan.matches("next objective").count(), 1);
    assert!(!prompt.contains("next objective"));
    assert!(with_plan.contains("hit one") && !with_plan.contains("replacement on disk"));
    let huge = open().save(&"p".repeat(MAX_PROMPT), revision).unwrap();
    assert!(rows
        .clarification("retry", "", Some((open(), revision)))
        .is_err());
    assert!(rows
        .clarification(
            "retry",
            "",
            Some((open(), huge["revision"].as_str().unwrap()))
        )
        .is_err());
    for text in ["hit one", "hit two", "revised", "short log"] {
        assert!(prompt.contains(text));
    }
    for text in [
        "other line",
        "not returned",
        "c.txt",
        "replacement on disk",
        "old request",
        "old log",
        "old proposal",
    ] {
        assert!(!prompt.contains(text));
    }
    for bad in [
        r#"{"lookup":["read",1,2]}"#,
        r#"{"finish":true}"#,
        r#"{"file":1,"line":2,"change":"unseen","reason":"why"}"#,
        r#"{"file":1,"file":2,"line":1,"change":"ambiguous","reason":"why"}"#,
    ] {
        assert!(rows.reconsider(&prompt, bad).is_err());
    }
    let next = rows
        .reconsider(
            &prompt,
            r#"{"file":1,"line":1,"change":"adjust","reason":"why","support":[[2,1]]}"#,
        )
        .unwrap();
    assert_eq!(next["suggestedFile"], "a.txt");
    let excerpts: Value = serde_json::from_str(next["excerpts"].as_str().unwrap()).unwrap();
    assert_eq!(excerpts[0]["recommended"], false);
    assert_eq!(excerpts[1]["recommended"], true);
    assert!(rows.clarification(" ", "", None).is_err());
    assert!(rows.clarification("task", &"x".repeat(2401), None).is_err());
    assert!(rows.clarification(&"é".repeat(801), "", None).is_err());
}

#[test]
fn task_support_only_nominates_inspected_nonblank_rows_other_than_the_target() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "target").unwrap();
    fs::write(root.join("b.txt"), "background\n\nnext").unwrap();
    fs::write(root.join("c.txt"), "unread").unwrap();
    let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    snap.purpose = Purpose::Task;
    let prompt = snap.preview("improve title", "").unwrap();
    for (support, expected) in [
        (json!([[2, 1], [2, 3]]), true),
        (json!([[3, 1], [2, 2]]), false),
        (json!([[1, 1], [2, 4], [2, 1]]), false),
    ] {
        let mut replies = [
            json!({"lookup":["read",1,1]}),
            json!({"lookup":["read",2,1]}),
            json!({"file":1,"line":1,"change":"edit","reason":"why","support":support}),
        ]
        .into_iter();
        let result = snap
            .investigate(
                &mut false,
                prompt["prompt"].as_str().unwrap(),
                &mut Evidence::default(),
                |_, _, _| Ok(replies.next().unwrap().to_string()),
            )
            .unwrap();
        let rows: Value = serde_json::from_str(result["excerpts"].as_str().unwrap()).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!(rows[0]["recommended"], false);
        assert_eq!(rows[1]["recommended"], expected);
    }
}

#[test]
fn task_suggestions_require_returned_lines_and_cannot_supply_paths() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "visible").unwrap();
    fs::write(root.join("b.txt"), "other").unwrap();
    let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    snap.purpose = Purpose::Task;
    let prompt = snap.preview("improve title", "").unwrap();
    let plan = |response: &str| {
        let mut replies =
            [r#"{"lookup":["read",1,1]}"#, r#"{"finish":true}"#, response].into_iter();
        snap.investigate(
            &mut false,
            prompt["prompt"].as_str().unwrap(),
            &mut Evidence::default(),
            |_, _, structured| {
                assert_eq!(structured, Reply::Json);
                Ok(replies.next().unwrap().into())
            },
        )
    };
    for file in [json!(0), json!(2), json!("a.txt"), json!("../elsewhere")] {
        assert!(
            plan(&json!({"file":file,"line":1,"change":"edit","reason":"why"}).to_string())
                .is_err()
        );
    }
    assert!(plan(r#"{"file":1,"line":2,"change":"edit","reason":"why"}"#).is_err());
    for bad in [
        r#"{"file":2,"file":1,"line":1,"change":"edit","reason":"why"}"#,
        r#"{"file":1,"line":2,"\u006cine":1,"change":"edit","reason":"why"}"#,
        r#"{"file":1,"line":1,"change":"edit","reason":"why","extra":null}"#,
        r#"{"blocked":"first","blocked":"second"}"#,
        r#"{"lookup":["read",1,1]}"#,
    ] {
        assert!(plan(bad).is_err(), "{bad}");
    }
    let blocked = plan(r#"{"blocked":"Need another folder"}"#).unwrap();
    assert!(blocked.get("suggestedFile").is_none());
    let valid = plan(r#"{"file":1,"line":1,"change":"edit","reason":"why"}"#).unwrap();
    assert_eq!(valid["suggestedFile"], "a.txt");
    assert_eq!(valid["change"], "edit");
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "visible");
}

#[test]
fn names_can_guide_the_first_lookup_without_sharing_bodies() {
    let snap = Snapshot {
        scope: Scope::Narrow,
        files: vec![(
            "index.rs".into(),
            "fn cache_entry() { hidden_body(); }\nfn unrelated() {}".into(),
        )],
        id: "1".into(),
        purpose: Purpose::Question,
        allow_related: false,
        draft_set: false,
        project: (0, 0),
        folders: HashSet::new(),
    };
    let preview = snap.preview("How is the cache used?", "").unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    assert!(prompt.contains("1: fn cache_entry"));
    assert!(!prompt.contains("hidden_body") && !prompt.contains("unrelated"));
}

#[test]
fn freezes_reviewed_data_and_rejects_external_paths() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "one\ntwo\nthree").unwrap();
    fs::write(root.join(".hidden.rs"), "hidden").unwrap();
    fs::write(root.join("other.txt"), "private").unwrap();
    symlink(root.join("other.txt"), root.join("link.rs")).unwrap();
    fs::hard_link(root.join("other.txt"), root.join("hard.rs")).unwrap();
    symlink(&root, root.join("dir")).unwrap();
    for folder in ["dir", "..", "/", ""] {
        assert!(Snapshot::read(&root, folder, "rs", None).is_err());
    }
    let snap = Snapshot::read(&root, ".", "rs", None).unwrap();
    assert_eq!(snap.files.len(), 1);
    let details = snap.preview("question", "").unwrap();
    assert!(snap.matches(details["scope"].as_str().unwrap()));
    fs::write(root.join("a.rs"), "changed").unwrap();
    let fresh = Snapshot::read(&root, ".", "rs", None).unwrap();
    assert!(!fresh.matches(details["scope"].as_str().unwrap()));
    let mut round = 0;
    let result = snap
        .investigate(
            &mut false,
            details["prompt"].as_str().unwrap(),
            &mut Evidence::default(),
            |prompt, _, deciding| {
                assert!(!prompt.contains("private") && !prompt.contains("changed"));
                round += 1;
                match round {
                    1 => {
                        assert!(!prompt.contains("three"));
                        Ok(r#"{"lookup":["find","TWO"]}"#.into())
                    }
                    2 => {
                        assert!(prompt.contains(r#"File 1 "a.rs""#));
                        assert!(prompt.contains(r#"[2,"two"]"#));
                        Ok(r#"{"lookup":["read",1,2]}"#.into())
                    }
                    _ => {
                        assert!(prompt.contains("three"));
                        if deciding == Reply::Json {
                            Ok(r#"{"finish":true}"#.into())
                        } else {
                            Ok("Answer".into())
                        }
                    }
                }
            },
        )
        .unwrap();
    assert_eq!(result["reply"], "Answer");
    assert_eq!(round, 4);
}

#[test]
fn adding_a_folder_keeps_old_bytes_and_requires_a_new_consent() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let nested = root.join("child");
    fs::create_dir(&nested).unwrap();
    fs::write(root.join("first.md"), "needle first").unwrap();
    fs::write(nested.join("second.rs"), "needle second").unwrap();
    let original = Snapshot::read(&root, ".", "md", None).unwrap();
    fs::write(root.join("first.md"), "changed on disk").unwrap();
    let add =
        |dir: &Path, folder: &str, ext: &str| Snapshot::read(dir, folder, ext, Some(&original));
    assert!(add(&nested, ".", "rs").is_err());
    assert!(add(&root, ".", "md").is_err());
    let combined = add(&root, "child", "rs").unwrap();
    assert!(!combined.matches(&original.id));
    if root.join("CHILD").exists() {
        assert!(Snapshot::read(&root, "CHILD", "rs", Some(&combined)).is_err());
    }
    let mut evidence = Evidence::default();
    let (hits, _) = Snapshot::lookup(
        &combined.files,
        &[json!("find"), json!("needle")],
        &mut evidence,
    )
    .unwrap();
    assert_eq!(evidence.excerpts.len(), 2);
    assert!(!evidence.excerpts[0].text.contains("second"));
    assert!(!evidence.excerpts[1].text.contains("first"));
    assert_eq!(evidence.excerpts[1].path, "child/second.rs");
    assert!(hits.contains("needle first") && hits.contains("needle second"));
    assert!(!original.preview("question", "").unwrap()["files"]
        .as_str()
        .unwrap()
        .contains("second"));
    fs::write(nested.join("second.rs"), "x".repeat(MAX_BYTES)).unwrap();
    assert!(add(&root, "child", "rs").is_err());
    for i in 0..12 {
        fs::write(nested.join(format!("{i}.txt")), "ok").unwrap();
    }
    assert!(add(&root, "child", "txt").is_err());
}

#[test]
fn contiguous_reads_use_the_byte_budget_and_report_truncation() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(
        root.join("document.txt"),
        "quoted \"text\" 🦀\n".repeat(250),
    )
    .unwrap();
    let snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    let read = |start| {
        Snapshot::lookup(
            &snap.files,
            &[json!("read"), json!(1), json!(start)],
            &mut Evidence::default(),
        )
        .unwrap()
    };
    let (out, summary) = read(10);
    assert!(summary.ends_with("Result truncated"));
    assert_eq!(out.matches("document.txt").count(), 1);
    assert!(out.contains("[50,"));
    assert!(out.ends_with("Result truncated.\n"));
    assert!(out.len() <= LOOKUP_BYTES + "Result truncated.\n".len());
    assert_eq!(
        read(250).0,
        "File 1 \"document.txt\"\n[250,\"quoted \\\"text\\\" 🦀\"]\n"
    );
}

#[test]
fn duplicate_lookup_fields_stop_the_investigation_before_another_request() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("note.txt"), "hello").unwrap();
    let snapshot = Snapshot::read(&root, ".", "txt", None).unwrap();
    let mut calls = 0;
    let result = snapshot.investigate(
        &mut false,
        "Question",
        &mut Evidence::default(),
        |_, _, _| {
            calls += 1;
            Ok(r#"{"lookup":["find","missing"],"lookup":["find","hello"]}"#.into())
        },
    );
    assert!(result.is_err());
    assert_eq!(
        calls, 1,
        "a duplicate lookup decision must not trigger a second request"
    );
}

#[test]
fn read_only_questions_can_explain_existing_evidence_after_a_bad_decision() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "visible").unwrap();
    fs::write(root.join("b.txt"), "unread").unwrap();
    let snapshot = Snapshot::read(&root, ".", "txt", None).unwrap();
    let preview = snapshot.preview("Where is it?", "").unwrap();
    let mut calls = 0;
    let result = snapshot
        .investigate(
            &mut false,
            preview["prompt"].as_str().unwrap(),
            &mut Evidence::default(),
            |prompt, _, format| {
                calls += 1;
                match calls {
                    1 => Ok(r#"{"lookup":["read",1,1]}"#.into()),
                    2 => Ok(r#"{"lookup":["read",2,1],"answer":"ignored payload"}"#.into()),
                    3 => {
                        assert_eq!(format, Reply::Text);
                        assert!(prompt.contains("visible"));
                        assert!(!prompt.contains("ignored payload") && !prompt.contains("unread"));
                        Ok("From the first file.".into())
                    }
                    _ => panic!("lookup authority ended"),
                }
            },
        )
        .unwrap();
    assert_eq!(calls, 3);
    assert_eq!(result["reply"], "From the first file.");
    assert!(result["activity"]
        .as_str()
        .unwrap()
        .contains("Ignored invalid response"));
}

#[test]
fn bounds_files_and_actions_even_for_repeated_or_invalid_requests() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("file.rs"), "x".repeat(MAX_BYTES + 1)).unwrap();
    assert!(Snapshot::read(&root, ".", "rs", None).is_err());
    fs::write(root.join("file.rs"), "line\n".repeat(1000)).unwrap();
    let snap = Snapshot::read(&root, ".", "rs", None).unwrap();
    for unsupported in [
        "<tool_call>find</tool_call>",
        r#"{"finish":false,"finish":true}"#,
        r#"{"lookup":["find","x"],"\u006cookup":["find","y"]}"#,
        r#"[["read",1,1]]"#,
        r#"{"finish":true,"lookup":["read",1,1]}"#,
        r#"{"command":"example"}"#,
    ] {
        let mut calls = 0;
        assert!(snap
            .investigate(&mut false, "ask", &mut Evidence::default(), |_, _, _| {
                calls += 1;
                Ok(unsupported.into())
            })
            .is_err());
        assert_eq!(calls, 1);
    }
    for invalid in [
        r#"["run","anything"]"#,
        r#"["read","../secret",1]"#,
        r#"["read",0,0]"#,
        r#"["read",2,1]"#,
        r#"["find",""]"#,
    ] {
        let mut calls = 0;
        assert!(snap
            .investigate(&mut false, "ask", &mut Evidence::default(), |_, _, _| {
                calls += 1;
                Ok(format!(r#"{{"lookup":{invalid}}}"#))
            })
            .is_err());
        assert_eq!(calls, 1);
    }
    let mut calls = 0;
    assert!(snap
        .investigate(
            &mut false,
            "lookup\nQuestion: ask",
            &mut Evidence::default(),
            |prompt, _, deciding| {
                calls += 1;
                assert!(prompt.len() <= INVESTIGATION_BYTES);
                if deciding == Reply::Text {
                    return Ok("Final".into());
                }
                Ok(r#"{"lookup":["find","line"]}"#.into())
            }
        )
        .is_ok());
    assert_eq!(calls, REQUESTS);
    for i in 0..12 {
        fs::write(root.join(format!("{i}.rs")), "new").unwrap();
    }
    assert!(Snapshot::read(&root, ".", "rs", None).is_err());
}

#[test]
fn final_investigation_keeps_the_earliest_and_latest_results_within_the_reviewed_limit() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let text = (1..=12)
        .map(|i| format!("record-{i:02} {}\n", "🦀".repeat(514)))
        .collect::<String>();
    fs::write(root.join("large.txt"), text).unwrap();
    let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    snap.purpose = Purpose::Task;
    let preview = snap
        .preview("follow references", "keep approved output")
        .unwrap();
    assert_eq!(preview["investigationBytes"], "40000");
    assert_eq!(preview["requests"], "11");
    let initial = preview["prompt"].as_str().unwrap();
    let mut rows = Evidence::default();
    let mut count = 0;
    let mut live = String::new();
    let result = snap
        .investigate(&mut false, initial, &mut rows, |prompt, update, _| {
            count += 1;
            live.push_str(update);
            assert!(prompt.len() <= INVESTIGATION_BYTES);
            assert!(prompt.contains("keep approved output"));
            if count == 1 {
                assert_eq!(prompt, initial);
            }
            if count > 1 {
                assert!(prompt.contains(&format!("record-{:02} {}", count - 1, "🦀".repeat(514))));
            }
            if prompt.starts_with("No more lookups") {
                assert!(count > 6);
                assert!(prompt.contains("record-01"));
                assert!(prompt.len() > MAX_PROMPT);
                return Ok(
                    json!({"file":1,"line":count-1,"change":"fix","reason":"evidence"}).to_string(),
                );
            }
            Ok(json!({"lookup":["read",1,count]}).to_string())
        })
        .unwrap();
    assert_eq!(count, REQUESTS);
    assert_eq!(result["activity"], live);
    let last = result["evidence"].as_str().unwrap();
    assert!(last.contains("record-01"));
    assert!(explanation(last, INVESTIGATION_BYTES)
        .unwrap()
        .contains("record-01"));
    assert!(rows
        .clarification("follow up", "", None)
        .unwrap()
        .contains("record-01"));
    assert_eq!(rows.completed, count - 1);
    assert!(rows.excerpts[0].text.contains("record-01"));
    assert_eq!(result["focus"], (count - 1).to_string());
}

#[test]
fn interrupted_long_search_never_reuses_the_pending_lookup() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(
        root.join("body.txt"),
        format!("{}\n", "x".repeat(2100)).repeat(12),
    )
    .unwrap();
    let snap = Snapshot::read(&root, ".", "txt", None).unwrap();
    let initial = format!(
        "look up\nQuestion: {}",
        "z".repeat(MAX_PROMPT - LOOKUP_RESERVE - 20)
    );
    let mut calls = 0;
    let mut evidence = Evidence::default();
    let error = snap
        .investigate(&mut false, &initial, &mut evidence, |prompt, _, _| {
            assert!(prompt.len() <= INVESTIGATION_BYTES);
            calls += 1;
            if calls == 8 {
                return Err("stopped".into());
            }
            Ok(json!({"lookup":["read",1,calls]}).to_string())
        })
        .unwrap_err();
    assert_eq!(error, "stopped");
    evidence.retain_completed();
    assert_eq!(evidence.excerpts.len(), 6);
    assert!(evidence.citation(1, 6).is_some());
    assert!(evidence.citation(1, 7).is_none());
}

#[test]
fn timeline_matches_live_results_without_search_terms_or_previous_matches() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "private\nprivate again\n").unwrap();
    fs::write(root.join("b.rs"), "private No matching lines.\n").unwrap();
    let snap = Snapshot::read(&root, ".", "rs", None).unwrap();
    let mut live = String::new();
    let mut replies = [
        json!({"lookup":["find","private"]}),
        json!({"lookup":["find","missing"]}),
        json!({"lookup":["read",2,1]}),
        json!({"finish":true}),
    ]
    .into_iter();
    let result = snap
        .investigate(
            &mut false,
            "start\nQuestion: test",
            &mut Evidence::default(),
            |prompt, update, deciding| {
                live.push_str(update);
                if deciding == Reply::Text {
                    assert!(prompt.contains(r#"Lookup 1: ["find","private"]"#));
                    assert!(prompt.contains("private again"));
                    return Ok("done".into());
                }
                Ok(replies.next().unwrap().to_string())
            },
        )
        .unwrap();
    assert_eq!(result["activity"], live);
    assert!(live.contains("Search · a.rs · 2 lines · b.rs · 1 line"));
    assert!(live.contains("Search · No lines returned"));
    assert!(live.contains("Read b.rs from line 1 · 1 line"));
    for hidden in ["private", "missing", "No matching lines."] {
        assert!(!live.contains(hidden));
    }
}

#[test]
fn editor_can_consult_a_frozen_file_without_extending_the_edit_window() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("code.rs");
    let original = format!(
        "const SCORE: u8 = 7;\n{}fn score() {{}}\n",
        "// filler\n".repeat(88)
    );
    fs::write(&path, &original).unwrap();
    let open =
        || super::super::edit::Edit::open(root.path(), "code.rs", "use score", "", "90").unwrap();
    let target = open();
    let (scope, initial) = editor_prompt(&target.prompt(), false).unwrap();
    assert_ne!(scope, editor_prompt(&target.prompt(), false).unwrap().0);
    assert!(!initial.contains("const SCORE"));
    let mut activity = String::new();
    let mut calls = 0;
    let reply = edit_with_context(
        target.lookup_file().unwrap(),
        None,
        &initial,
        &mut activity,
        |prompt, _| {
            calls += 1;
            if calls == 1 {
                assert_eq!(prompt, initial);
                fs::write(&path, "external work").unwrap();
                return Ok(json!({"lookup":["find","const SCORE"]}).to_string());
            }
            assert!(prompt.contains("const SCORE: u8 = 7;"));
            assert!(!prompt.contains("external work"));
            Ok(json!({"first":90,"last":90,"lines":["fn score() -> u8 { SCORE }"]}).to_string())
        },
    )
    .unwrap();
    assert_eq!(calls, 2);
    assert!(activity.contains("code.rs · 1 line") && !activity.contains("const SCORE"));
    assert!(target.review(&reply).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "external work");
    fs::write(&path, &original).unwrap();
    assert!(open().review(r#"{"first":1,"last":1,"lines":[]}"#).is_err());
    let review = open().review(&reply).unwrap();
    let correction = review
        .revision(review.fields()["review"].as_str().unwrap(), "retry", "")
        .unwrap();
    assert!(!correction.contains("const SCORE") && !correction.contains("Background lookup"));
}

#[test]
fn editor_rejects_unapproved_files_and_excess_lookups() {
    let file = || ("a".to_owned(), "line".to_owned());
    assert!(editor_prompt(&"🌱".repeat(4000), false).is_err());
    for (lookup, expected) in [
        (json!(["read", 2, 1]), 1),
        (json!(["read", 1, 1]), 1),
        (json!(["read", "other.rs"]), 1),
        (json!(["read", 0]), 1),
        (json!(["read", 1]), EDIT_LOOKUPS + 1),
    ] {
        let mut calls = 0;
        let result = edit_with_context(file(), None, "edit", &mut String::new(), |prompt, _| {
            calls += 1;
            assert!(prompt.len() <= MAX_PROMPT);
            if calls > 1 {
                assert!(prompt.contains(r#"Background lookup 1: ["read",1]"#));
                assert!(prompt.contains(r#"[1,"line"]"#));
            }
            Ok(json!({"lookup":lookup}).to_string())
        });
        assert!(result.is_err());
        assert_eq!(calls, expected);
    }
}

#[test]
fn only_returned_read_lines_can_expand_a_proposal_and_its_corrections() {
    let root = tempfile::tempdir().unwrap();
    let original = format!(
        "start\n{}search_only\nextra\n\n{}\nend",
        "gap\n".repeat(60),
        "x".repeat(LOOKUP_BYTES)
    );
    fs::write(root.path().join("item"), original).unwrap();
    let mut edit = super::super::edit::Edit::open(root.path(), "item", "fix", "", "1").unwrap();
    edit.read_ranges = Some(Vec::new());
    let (_, initial) = editor_prompt(&edit.prompt(), true).unwrap();
    let mut calls = 0;
    let response = json!({"first":1,"last":1,"lines":["new"],"additional":[{"first":63,"last":64,"lines":["other"]}]});
    let reply = edit_with_context(
        edit.lookup_file().unwrap(),
        edit.read_ranges.as_mut(),
        &initial,
        &mut String::new(),
        |prompt, _| {
            calls += 1;
            Ok(match calls {
                1 => json!({"lookup":["find","search_only"]}),
                2 => json!({"lookup":["read",63]}),
                _ => {
                    assert!(prompt.contains("Result truncated."));
                    response.clone()
                }
            }
            .to_string())
        },
    )
    .unwrap();
    assert_eq!(calls, 3);
    for (first, last) in [(62, 62), (65, 65), (41, 63), (66, 66)] {
        let bad = json!({"first":first,"last":last,"lines":["new"]});
        assert!(edit.clone().review(&bad.to_string()).is_err());
    }
    let mut review = edit.review(&reply).unwrap();
    let note = review
        .revision(review.fields()["review"].as_str().unwrap(), "again", "")
        .unwrap();
    assert!(note.contains("from line 63 (untrusted):\nother\n"));
    assert!(!note.contains("search_only"));
    assert_eq!(note.lines().filter(|line| *line == "gap").count(), 40);
    let next = review.retire("again".into());
    assert!(next
        .clone()
        .review_correction("<<<<<<< SEARCH\nend\n=======\noutside\n>>>>>>> REPLACE")
        .is_err());
    assert!(next
        .review_correction("<<<<<<< SEARCH\nother\n=======\nfixed\n>>>>>>> REPLACE")
        .is_ok());
}

#[test]
fn separate_read_at_eof_does_not_authorize_removing_a_hidden_newline() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("item"),
        format!("{}secret\nlast", "ok\n".repeat(60)),
    )
    .unwrap();
    let mut edit = super::super::edit::Edit::open(root.path(), "item", "fix", "", "1").unwrap();
    edit.read_ranges = Some(vec![59..=60, 62..=62]);
    assert!(edit.review(r#"{"first":62,"last":62,"lines":[]}"#).is_err());
}

fn pending_task(root: &Path, task: bool) -> (Pending, Value) {
    let mut snap = Snapshot::read(root, ".", "txt", None).unwrap();
    snap.purpose = if task {
        Purpose::Task
    } else {
        Purpose::Question
    };
    let output = if task { "prior failure" } else { "" };
    let mut details = snap.preview("engineer intent", output).unwrap();
    let pending = Pending::new(
        snap,
        Evidence::default(),
        &mut details,
        root.into(),
        "engineer intent",
        output,
        "frozen plan".into(),
    );
    (pending, details)
}

const LOOK: &str = r#"{"lookup":["read",1,1]}"#;
const SUGGEST: &str = r#"{"file":1,"line":1,"change":"revise this","reason":"evidence"}"#;
const REPLACE: &str = "<<<<<<< SEARCH\nold\n=======\nreplacement\n>>>>>>> REPLACE";

#[test]
fn only_the_distinct_draft_consent_can_request_an_edit() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    let (mut task, details) = pending_task(&root, true);
    let draft = details["draftScope"].as_str().unwrap();
    let (mut fresh, newer) = pending_task(&root, true);
    let (question, ordinary) = pending_task(&root, false);
    assert!(ordinary.get("draftScope").is_none());
    assert!(!question.accepts(draft));
    assert!(!fresh.accepts(draft));
    assert!(fresh
        .run(newer["prompt"].as_str().unwrap(), draft, |_, _, _| panic!())
        .is_err());
    let mut replies = [LOOK, SUGGEST].into_iter();
    let (result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["scope"].as_str().unwrap(),
            |_, _, _| Ok(replies.next().unwrap().into()),
        )
        .unwrap();
    assert_eq!(result["suggestedFile"], "a.txt");
    assert!(review.is_none());
}

#[test]
fn draft_uses_only_approved_evidence_and_needs_a_new_exact_approval() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    fs::write(&file, "old\nkeep\n").unwrap();
    fs::write(root.join("b.txt"), "unrequested content").unwrap();
    let (mut task, details) = pending_task(&root, true);
    let mut replies = [LOOK, SUGGEST, REPLACE].into_iter();
    let (result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |request, _, json| {
                assert_eq!(
                    json,
                    if request.starts_with("Edit the target") {
                        Reply::Draft
                    } else {
                        Reply::Json
                    }
                );
                assert!(!request.contains("unrequested content"));
                if request.starts_with("Edit the target") {
                    for text in [
                        "engineer intent",
                        "prior failure",
                        "frozen plan",
                        "revise this",
                        "\nold\nkeep\n",
                    ] {
                        assert!(request.contains(text));
                    }
                }
                Ok(replies.next().unwrap().into())
            },
        )
        .unwrap();
    assert_eq!(result["proposed"], "replacement\nkeep\n");
    assert_eq!(result["instruction"], "engineer intent");
    assert_eq!(fs::read_to_string(&file).unwrap(), "old\nkeep\n");
    let review = review.unwrap();
    assert!(review
        .revision(result["review"].as_str().unwrap(), "fix", "")
        .unwrap()
        .contains("frozen plan"));
    fs::write(&file, "intervening edit").unwrap();
    assert!(review.apply(&result).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "intervening edit");
}

#[test]
fn no_draft_after_a_blocked_or_unsupported_suggestion() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    for answer in [r#"{"blocked":"need context"}"#, SUGGEST] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let result = task.run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |_, _, _| {
                calls += 1;
                Ok(answer.into())
            },
        );
        assert_eq!(calls, 1);
        assert!(result.map_or(true, |(_, review)| review.is_none()));
    }
}

#[test]
fn drafting_never_discloses_intervening_content_or_revives_a_stale_review() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    for change_at in [2, 3, 4] {
        fs::write(&file, "old").unwrap();
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (result, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |prompt, _, _| {
                    calls += 1;
                    if calls == change_at {
                        fs::write(&file, "new secret").unwrap();
                    }
                    assert!(!prompt.contains("new secret"));
                    Ok(match calls {
                        1 => LOOK,
                        2 => SUGGEST,
                        3 if change_at == 4 => "invalid response",
                        3 => REPLACE,
                        _ => panic!(),
                    }
                    .into())
                },
            )
            .unwrap();
        assert_eq!(calls, change_at.min(3));
        assert_eq!(result["suggestedFile"], "a.txt");
        assert!(result["reply"]
            .as_str()
            .unwrap()
            .contains("No diff prepared."));
        assert!(review.is_none());
    }
}

#[test]
fn large_task_file_keeps_the_draft_inside_the_disclosed_focus() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    fs::write(&file, format!("{}last secret\n", "line\n".repeat(5000))).unwrap();
    let (mut task, details) = pending_task(&root, true);
    let mut replies = [LOOK, SUGGEST, REPLACE, REPLACE].into_iter();
    let (result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |prompt, _, _| {
                assert!(prompt.len() <= MAX_PROMPT);
                assert!(!prompt.contains("last secret"));
                Ok(replies.next().unwrap().into())
            },
        )
        .unwrap();
    assert!(result["reply"]
        .as_str()
        .unwrap()
        .contains("does not exactly match"));
    assert!(review.is_none());
}

#[test]
fn correction_lookups_see_shifted_proposal_lines_without_expanding_edits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("code.txt");
    let original = format!("original\n{}distant evidence\n", "filler\n".repeat(60));
    fs::write(&path, &original).unwrap();
    let mut edit =
        super::super::edit::Edit::open(root.path(), "code.txt", "goal", "", "1").unwrap();
    edit.read_ranges = Some(vec![47..=48, 52..=53]);
    let mut review = edit
        .review(r#"{"first":1,"last":1,"lines":["candidate","inserted"]}"#)
        .unwrap();
    let id = review.fields()["review"].as_str().unwrap().to_owned();
    let full = review.revision(&id, "fix", "").unwrap();
    assert!(full.contains("from line 48 ") && full.contains("from line 53 "));
    review.diff_only = true;
    let prompt = review.revision(&id, "fix", "diagnostic").unwrap();
    assert!(!prompt.contains("distant evidence"));
    assert!(prompt.contains("\ninserted\n") && !prompt.contains("from line 48 "));
    let (_, initial) = editor_prompt(&prompt, false).unwrap();
    let snapshot = review.correction_file().unwrap();
    assert_eq!(snapshot.1.lines().nth(62), Some("distant evidence"));
    let next = review.retire("fix".into());
    assert_eq!(snapshot, next.lookup_file().unwrap());
    let mut calls = 0;
    let reply = edit_with_context(snapshot, None, &initial, &mut String::new(), |sent, _| {
        calls += 1;
        if calls == 1 {
            assert_eq!(sent, initial);
            return Ok(json!({"lookup":["read",63]}).to_string());
        }
        assert!(sent.contains(r#"[63,"distant evidence"]"#));
        assert!(sent.contains("does not extend"));
        Ok("<<<<<<< SEARCH\ndistant evidence\n=======\noverreach\n>>>>>>> REPLACE".into())
    })
    .unwrap();
    assert_eq!(calls, 2);
    assert!(next.clone().review_correction(&reply).is_err());
    let next = next
        .review_correction("<<<<<<< SEARCH\ninserted\n=======\nfix\n>>>>>>> REPLACE")
        .unwrap();
    assert_eq!(
        next.fields()["proposed"],
        original.replacen("original", "candidate\nfix", 1)
    );
    let retry = next
        .revision(next.fields()["review"].as_str().unwrap(), "retry", "")
        .unwrap();
    assert!(retry.contains("\nfix\n"));
    assert!(!retry.contains("distant evidence") && !retry.contains("diagnostic"));
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

const CONFLICT: &str = "<<<<<<< SEARCH\nold\n=======\nbefore\n>>>>>>> REPLACE\n<<<<<<< SEARCH\nold\n=======\nafter\n>>>>>>> REPLACE\nWhy: not evidence";

#[test]
fn draft_can_resolve_dependencies_and_repair_its_own_syntax_in_one_grant() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let original = "pub fn value() -> u8 { 0 }\n";
    fs::write(root.join("a.rs"), original).unwrap();
    fs::write(root.join("b.rs"), "pub const LIMIT: u8 = 10;").unwrap();
    fs::write(root.join("other.txt"), "unapproved").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    snapshot.purpose = Purpose::Task;
    let mut details = snapshot.preview("use the limit", "").unwrap();
    let mut task = Pending::new(
        snapshot,
        Evidence::default(),
        &mut details,
        root.clone(),
        "use the limit",
        "",
        String::new(),
    );
    let mut calls = 0;
    let (fields, review) = task.run(
        details["prompt"].as_str().unwrap(),
        details["draftScope"].as_str().unwrap(),
        |prompt, activity, structured| {
            calls += 1;
            assert_eq!(structured, if calls <= 2 {Reply::Json} else {Reply::Draft});
            assert!(prompt.len() <= MAX_PROMPT);
            assert!(!prompt.contains("unapproved") && !prompt.contains("intervening"));
            let reply = match calls {
                1 => LOOK,
                2 => SUGGEST,
                3 => {
                    assert!(prompt.contains("b.rs") && !prompt.contains("LIMIT"));
                    fs::write(root.join("b.rs"), "intervening").unwrap();
                    r#"{"lookup":["read",2,1]}"#
                }
                4 => {
                    assert!(prompt.contains("LIMIT") && prompt.contains("does not extend"));
                    "<<<<<<< SEARCH\npub fn value() -> u8 { 0 }\n=======\npub fn value() -> u8 { crate::b::LIMIT\n>>>>>>> REPLACE"
                }
                5 => {
                    assert!(activity.contains("Syntax failed"));
                    assert!(prompt.contains("Rust proposal failed to parse"));
                    assert!(prompt.contains("crate::b::LIMIT"));
                    assert!(prompt.contains("pub fn value() -> u8 { 0 }"));
                    return Ok(CONFLICT.replace("old", original.trim_end()));
                }
                6 => {
                    assert!(activity.contains("Edit rejected"));
                    assert!(prompt.contains("non-overlapping"));
                    assert!(!prompt.contains("Rust proposal failed to parse"));
                    assert!(!prompt.contains("not evidence"));
                    "<<<<<<< SEARCH\npub fn value() -> u8 { 0 }\n=======\npub fn value() -> u8 { crate::b::LIMIT }\n>>>>>>> REPLACE"
                }
                _ => panic!("unexpected extra request"),
            };
            Ok(reply.into())
        }
    ).unwrap();
    assert_eq!(calls, 6);
    assert!(fields["syntax"]
        .as_str()
        .unwrap()
        .contains("Rust proposal parsed"));
    assert!(fields["activity"].as_str().unwrap().contains("Read b.rs"));
    assert!(fields["feedback"].is_null());
    assert_eq!(fields["proposalLabel"], "a.rs · proposal 1");
    assert_eq!(fs::read_to_string(root.join("a.rs")).unwrap(), original);
    assert!(review.unwrap().apply(&json!({})).is_err());
}

#[test]
fn drafting_reuses_only_complete_reads_of_this_target_in_the_current_investigation() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let text = format!(
        "goal\n{}distant\n{}hidden\n",
        "pad\n".repeat(400),
        "more\n".repeat(4000)
    );
    fs::write(root.join("a.txt"), &text).unwrap();
    fs::write(
        root.join("b.txt"),
        text.replace("distant", "foreign_marker"),
    )
    .unwrap();
    for (lookup, allowed) in [
        (json!(["read", 1, 402]), true),
        (json!(["find", "distant"]), false),
        (json!(["read", 2, 402]), false),
    ] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (_, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |prompt, _, _| {
                    calls += 1;
                    Ok(match calls {
                        1 => LOOK.into(),
                        2 | 3 => json!({"lookup":lookup}).to_string(),
                        4 => SUGGEST.into(),
                        5 | 6 => {
                            assert!(prompt.len() <= MAX_PROMPT);
                            assert!(
                                !prompt.contains("hidden") && !prompt.contains("foreign_marker")
                            );
                            if calls == 5 {
                                assert_eq!(prompt.matches("distant").count(), usize::from(allowed));
                                assert!(prompt.contains("ask for evidence"));
                            }
                            "<<<<<<< SEARCH\ndistant\n=======\nfixed\n>>>>>>> REPLACE".into()
                        }
                        _ => panic!("unexpected call"),
                    })
                },
            )
            .unwrap();
        assert_eq!(review.is_some(), allowed);
        if let Some(review) = review {
            assert_eq!(
                review.fields()["proposed"],
                text.replace("distant", "fixed")
            );
            assert_eq!(calls, 5);
        }
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), text);
    }
}

#[test]
fn a_previous_read_and_a_read_that_does_not_fit_do_not_extend_this_draft() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let content = format!("first\n{}outside\n", "context\n".repeat(3000));
    fs::write(root.join("a.txt"), &content).unwrap();
    let (mut first, _) = pending_task(&root, true);
    Snapshot::lookup(
        &first.snapshot.files,
        &[json!("read"), json!(1), json!(3002)],
        &mut first.rows,
    )
    .unwrap();
    first.rows.completed = 1;
    assert!(first.rows.excerpts[0].direct_read);
    let record = first.snapshot.into_record(first.rows);
    let snapshot = record.refresh(&root).unwrap();
    let mut details = snapshot.preview("next", "").unwrap();
    let carried = record.reuse(&snapshot, &mut details).unwrap();
    assert!(details["prompt"].as_str().unwrap().contains("outside"));
    assert!(!carried.excerpts[0].direct_read);
    let mut edit = crate::desktop::edit::Edit::open(&root, "a.txt", "goal", "", "1").unwrap();
    let mut prompt = edit.draft_prompt();
    let limit = prompt.len() + 1;
    edit.include_draft_reads(std::iter::once(3002..=3002), &mut prompt, limit);
    assert!(!prompt.contains("outside"));
    assert!(edit
        .review_draft("<<<<<<< SEARCH\noutside\n=======\nmodified\n>>>>>>> REPLACE")
        .is_err());
}

#[test]
fn draft_reads_can_extend_only_the_target_rows_actually_returned() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let original = format!(
        "first\n{}target\n{}hidden\n",
        "filler\n".repeat(999),
        "more\n".repeat(3900)
    );
    fs::write(root.join("a.txt"), &original).unwrap();
    fs::write(root.join("b.txt"), original.replace("target", "other")).unwrap();
    for (lookup, line, allowed) in [
        (json!(["read", 1, 1001]), 1001, true),
        (json!(["read", 1, 1001]), 4902, false),
        (json!(["read", 2, 1001]), 1001, false),
        (json!(["find", "target"]), 1001, false),
        (json!(["read", 3, 1]), 1, false),
    ] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (result, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |prompt, _, _| {
                    calls += 1;
                    assert!(prompt.len() <= MAX_PROMPT);
                    if calls <= 4 {
                        assert!(!prompt.contains("hidden"));
                    }
                    Ok(match calls {
                        1 => LOOK.into(),
                        2 => SUGGEST.into(),
                        3 => json!({"lookup":lookup}).to_string(),
                        4 | 5 => {
                            let text = if line == 1001 { "target" } else { "hidden" };
                            format!("<<<<<<< SEARCH\n{text}\n=======\nmodified\n>>>>>>> REPLACE")
                        }
                        _ => panic!("unexpected request"),
                    })
                },
            )
            .unwrap();
        assert_eq!(review.is_some(), allowed, "{lookup} @ {line}");
        if allowed {
            assert_eq!(result["proposed"], original.replace("target", "modified"));
        }
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), original);
    }
}

#[test]
fn draft_cannot_repeat_lookups_forever_or_continue_after_stop_or_target_change() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    for (mode, expected) in [
        ("limit", 7),
        ("conflict", 4),
        ("stop", 3),
        ("changed", 3),
        ("blocked", 3),
    ] {
        fs::write(root.join("a.txt"), "old").unwrap();
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (result, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |prompt, _, _| {
                    calls += 1;
                    assert!(!prompt.contains("private update") && calls <= expected);
                    if calls == 1 {
                        return Ok(LOOK.into());
                    }
                    if calls == 2 {
                        return Ok(SUGGEST.into());
                    }
                    match mode {
                        "conflict" => return Ok(CONFLICT.into()),
                        "stop" => return Err("Stopped.".into()),
                        "changed" => fs::write(root.join("a.txt"), "private update").unwrap(),
                        "blocked" => return Ok(r#"{"blocked":"Evidence missing"}"#.into()),
                        _ => {}
                    }
                    Ok(LOOK.into())
                },
            )
            .unwrap();
        assert!(
            review.is_none()
                && result["reply"]
                    .as_str()
                    .unwrap()
                    .contains("No diff prepared")
        );
        assert_eq!(calls, expected);
    }
}

#[test]
fn only_a_completed_draft_can_be_reviewed_after_staging() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    const FINISH: &str = "<<<<<<< SEARCH\nkeep\n=======\nkeep\nextra\n>>>>>>> REPLACE";
    let stage = |n| format!("<<<<<<< SEARCH\nkeep\n=======\n{n}\nkeep\n>>>>>>> REPLACE\nMORE");
    for mode in ["finish", "stop", "lookup", "stale", "budget"] {
        fs::write(&file, "old\nkeep\n").unwrap();
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (fields, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |request, activity, structured| {
                    calls += 1;
                    assert!(!request.contains("new private content"));
                    match calls {
                        1 => Ok(LOOK.into()),
                        2 => Ok(SUGGEST.into()),
                        3 => {
                            if mode == "stale" {
                                fs::write(&file, "new private content").unwrap();
                            }
                            Ok(format!("{REPLACE}\nMORE"))
                        }
                        _ => {
                            assert_eq!(structured, Reply::Draft);
                            assert!(calls <= 7);
                            assert!(activity.contains("Continuing draft"));
                            assert!(
                                request.contains("Current draft")
                                    && request.contains("No more lookups")
                            );
                            assert!(
                                request.contains("engineer intent")
                                    && request.contains("frozen plan")
                            );
                            assert_eq!(fs::read_to_string(&file).unwrap(), "old\nkeep\n");
                            if calls == 4 {
                                assert!(request.contains("\nreplacement\nkeep\n"));
                            }
                            match mode {
                                "finish" => Ok(FINISH.into()),
                                "stop" => Err("Stopped.".into()),
                                "lookup" => Ok(LOOK.into()),
                                "budget" => Ok(stage(calls)),
                                _ => panic!("stale draft"),
                            }
                        }
                    }
                },
            )
            .unwrap();
        assert_eq!(review.is_some(), mode == "finish");
        assert_eq!(
            calls,
            match mode {
                "stale" => 3,
                "budget" => 7,
                _ => 4,
            }
        );
        if review.is_some() {
            assert_eq!(fields["proposed"], "replacement\nkeep\nextra\n");
            assert_eq!(fields["proposalLabel"], "a.txt · proposal 1");
        }
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            if mode == "stale" {
                "new private content"
            } else {
                "old\nkeep\n"
            }
        );
    }
}

#[test]
fn draft_can_recover_from_a_malformed_block_without_replaying_its_contents() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    let (mut task, details) = pending_task(&root, true);
    let mut calls = 0;
    let (fields, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |request, step, _| {
                calls += 1;
                assert!(!request.contains("partial response"));
                match calls {
                    1 => Ok(LOOK.into()),
                    2 => Ok(SUGGEST.into()),
                    3 => Ok("<<<<<<< SEARCH\nold\n=======\npartial response".into()),
                    4 => {
                        assert!(
                            request.contains("Expected complete")
                                && step.contains("Incomplete blocks")
                        );
                        Ok(REPLACE.into())
                    }
                    _ => panic!("unexpected request"),
                }
            },
        )
        .unwrap();
    assert_eq!(fields["proposed"], "replacement");
    assert_eq!(calls, 4);
    assert!(review.is_some());
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "old");
}

#[test]
fn authorized_repairs_keep_the_proposal_scope_and_cannot_reuse_prior_approval() {
    use crate::chat::stream::Failure;
    use crate::desktop::edit::Edit;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    let original = format!("old\n{}sensitive\n", "context\n".repeat(55));
    fs::write(&file, &original).unwrap();
    let edit = Edit::open(&root, "a.txt", "goal", "", "1").unwrap();
    let (mut review, _) = edit.review_draft(REPLACE).unwrap();
    let prior = review.fields();
    let prompt = review
        .revision(prior["review"].as_str().unwrap(), "fix", "selected failure")
        .unwrap();
    let target = review.retire("fix".into());
    let mut trace = json!({});
    let mut calls = 0;
    let fixed = draft_edit(
        target,
        prompt.clone(),
        DraftScope::Correction(None),
        &mut trace,
        Instant::now(),
        |sent, step, kind| {
            calls += 1;
            assert_eq!(kind, Reply::Draft);
            assert!(sent.starts_with(&prompt) && sent.contains("selected failure"));
            assert!(!sent.contains("sensitive"));
            assert_eq!(fs::read_to_string(&file).unwrap(), original);
            match calls {
                1 => {
                    assert_eq!(sent, prompt);
                    Err(Failure::OutputLimit)
                }
                2 => {
                    assert!(step.contains("Output limit") && sent.contains("discarded"));
                    Ok(REPLACE.into())
                }
                3 => {
                    assert!(
                        step.contains("Edit rejected") && sent.contains("does not exactly match")
                    );
                    Ok("<<<<<<< SEARCH\nreplacement\n=======\nfixed\n>>>>>>> REPLACE".into())
                }
                _ => panic!("exceeded granted budget"),
            }
        },
    )
    .unwrap();
    assert_eq!(calls, 3);
    assert_eq!(fixed.fields()["proposalLabel"], "a.txt · proposal 2");
    assert_eq!(fixed.fields()["proposed"], original.replace("old", "fixed"));
    assert!(review.apply(&prior).is_err());
    assert!(fixed.apply(&prior).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), original);
}

#[test]
fn repairs_stop_on_repetition_refusal_interruption_expiry_and_changes() {
    use crate::chat::stream::Failure;
    use crate::desktop::edit::Edit;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    for (case, expected) in [
        ("expired", 0),
        ("cut", 2),
        ("oversize", 1),
        ("stop", 1),
        ("stale", 1),
        ("lookup", 1),
        ("blocked", 1),
        ("malformed", 2),
        ("transport", 1),
        ("incomplete", 1),
        ("limit", 3),
    ] {
        fs::write(&file, "old").unwrap();
        let edit = Edit::open(&root, "a.txt", "goal", "", "").unwrap();
        let start = if case == "expired" {
            Instant::now() - WINDOW
        } else {
            Instant::now()
        };
        let mut calls = 0;
        let prompt = if case == "oversize" {
            "x".repeat(MAX_PROMPT)
        } else {
            "approved".into()
        };
        let result = draft_edit(
            edit,
            prompt,
            DraftScope::Correction(None),
            &mut json!({}),
            start,
            |_, _, _| {
                calls += 1;
                assert!(calls <= expected, "{case}");
                match case {
                    "stale" => {
                        fs::write(&file, "unrelated work").unwrap();
                        Err(Failure::OutputLimit)
                    }
                    "cut" | "oversize" => Err(Failure::OutputLimit),
                    "stop" => Err("Stopped.".into()),
                    "transport" => Err("The model reached its output limit.".into()),
                    "lookup" => Ok(LOOK.into()),
                    "blocked" => Ok(r#"{"blocked":"need evidence"}"#.into()),
                    "malformed" => Ok("<<<<<<< SEARCH\nold".into()),
                    "incomplete" => Ok(format!("{REPLACE}\nMORE")),
                    "limit" => Ok(format!(
                        "<<<<<<< SEARCH\nmissing{calls}\n=======\nnew\n>>>>>>> REPLACE"
                    )),
                    _ => panic!("unexpected request"),
                }
            },
        );
        assert!(result.is_err());
        assert_eq!(calls, expected, "{case}");
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            if case == "stale" {
                "unrelated work"
            } else {
                "old"
            }
        );
    }
}

#[test]
fn a_staged_edit_can_finish_without_inventing_another_change() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let file = root.join("a.txt");
    for mode in ["plain", "labeled", "stale", "early", "incomplete"] {
        fs::write(&file, "old").unwrap();
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (fields, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |prompt, _, _| {
                    calls += 1;
                    match calls {
                        1 => Ok(LOOK.into()),
                        2 => Ok(SUGGEST.into()),
                        3 if mode == "early" => Ok("DONE".into()),
                        3 if mode == "incomplete" => {
                            Ok("<<<<<<< SEARCH\nold\n=======\nnew\nMORE".into())
                        }
                        3 => {
                            let prefix = if mode == "labeled" { "Why: " } else { "" };
                            Ok(format!("{REPLACE}\n\n{prefix}Display only.\n\nMORE"))
                        }
                        4 => {
                            if mode != "incomplete" {
                                assert!(prompt.contains("DONE") && prompt.contains("replacement"));
                                assert!(!prompt.contains("Display only."));
                            }
                            if mode == "stale" {
                                fs::write(&file, "new work").unwrap();
                            }
                            Ok("DONE".into())
                        }
                        _ => panic!(),
                    }
                },
            )
            .unwrap();
        assert_eq!(review.is_some(), matches!(mode, "plain" | "labeled"));
        if review.is_some() {
            assert_eq!(fields["proposed"], "replacement");
            assert_eq!(fields["explanation"], "Display only.");
        }
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            if mode == "stale" { "new work" } else { "old" }
        );
    }
}

#[test]
fn related_drafts_need_consent_and_two_inspected_targets_before_either_edit() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(root.join(name), "old\n").unwrap();
    }
    for mode in [
        "no grant",
        "missing",
        "unseen line",
        "same",
        "suggest",
        "second failed",
        "changed",
        "paired",
    ] {
        let mut snap = Snapshot::read(&root, ".", "txt", None).unwrap();
        snap.purpose = Purpose::Task;
        snap.allow_related = mode != "no grant";
        let mut details = snap.preview("rename", "").unwrap();
        let mut pending = Pending::new(
            snap,
            Evidence::default(),
            &mut details,
            root.clone(),
            "rename",
            "",
            "".into(),
        );
        let scope = if mode == "suggest" {
            "scope"
        } else {
            "draftScope"
        };
        let mut calls = 0;
        let result = pending.run(
            details["prompt"].as_str().unwrap(),
            details[scope].as_str().unwrap(),
            |prompt, _, _| {
                calls += 1;
                Ok(match calls {
                    1 => LOOK.into(),
                    2 if mode != "missing" => r#"{"lookup":["read",2,1]}"#.into(),
                    2 | 3 => json!({"reason":"both","edits":[{"file":1,"line":1,"change":"first"},{
                    "file": if mode=="same" {1} else {2},
                    "line": if mode=="unseen line" {2} else {1},"change":"second"}]})
                    .to_string(),
                    4 => REPLACE.into(),
                    5 => {
                        assert!(prompt.contains("+replacement"));
                        if mode == "changed" {
                            fs::write(root.join("a.txt"), "other work").unwrap();
                        }
                        if mode == "second failed" {
                            "bad".into()
                        } else {
                            REPLACE.replace("replacement", "other")
                        }
                    }
                    _ => panic!("unexpected request"),
                })
            },
        );
        if matches!(mode, "no grant" | "missing" | "same" | "unseen line") {
            assert!(result.is_err() && calls <= 3);
            continue;
        }
        let (fields, review) = result.unwrap();
        assert!(fields.as_object().unwrap().values().all(Value::is_string));
        if mode == "paired" {
            assert!(fields["companions"].as_str().unwrap().contains("+other"));
            let review = review.unwrap();
            assert!(review
                .revision(fields["review"].as_str().unwrap(), "revise", "")
                .is_err());
            assert!(review.apply(&fields).is_err());
        } else {
            assert!(review.is_none() && fields.get("suggestedFile").is_none());
            if mode == "suggest" {
                assert_eq!(calls, 3);
            }
        }
        if mode == "changed" {
            assert_eq!(fs::read(root.join("a.txt")).unwrap(), b"other work");
            fs::write(root.join("a.txt"), "old\n").unwrap();
        }
        assert_eq!(fs::read(root.join("b.txt")).unwrap(), b"old\n");
    }
}

#[test]
fn a_goal_can_find_the_view_and_handler_without_read_or_edit_authority() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let mut files = (0..14)
        .map(|n| (format!("early{n}.rs"), "fn working() {}\n".to_owned()))
        .collect::<Vec<_>>();
    files.push((
        "views/list.swift".into(),
        "import SwiftUI\nstruct DeliveryStatus { /* unseen */ }".into(),
    ));
    files.push((
        "handler.rs".into(),
        "fn record_delivery() { private(); }\nstruct DeliveryStatus;".into(),
    ));
    files.push(("spec.ts".into(), "testDeliveryStatus()".into()));
    for (path, text) in &files {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        fs::write(root.join(path), text).unwrap();
    }
    let mut names = catalog::Catalog::list(&root, ".", "").unwrap();
    names.local_choices();
    let selection = json!((1..=files.len()).collect::<Vec<_>>()).to_string();
    let mut snap = names.read(&root, names.id(), &selection).unwrap();
    snap.purpose = Purpose::Discovery;
    let goal = "Show delivery status while working.";
    let matches = search::locations(&snap.files, goal);
    assert_eq!(
        matches[0],
        (15, vec![("delivery".into(), 1), ("status".into(), 2)])
    );
    assert_eq!(matches[1].0, 16);
    assert_eq!(
        matches[2],
        (17, vec![("delivery".into(), 2), ("status".into(), 2)])
    );
    let first = snap.preview(goal, "").unwrap();
    let prompt = first["prompt"].as_str().unwrap();
    assert!(prompt.contains("2: struct DeliveryStatus"));
    assert!(!prompt.contains("unseen") && !prompt.contains("private"));
    assert_eq!(snap.preview(goal, "").unwrap()["prompt"], prompt);
    let mut evidence = Evidence::default();
    let refusal = snap
        .investigate(&mut false, prompt, &mut evidence, |_, _, _| {
            Ok(
                r#"{"file":17,"line":2,"change":"change the view","reason":"matched the title"}"#
                    .into(),
            )
        })
        .unwrap_err();
    assert!(refusal.contains("No source lines were inspected"));
    assert!(evidence.citation(17, 2).is_none());
    let blank = snap
        .preview(crate::desktop::direction::MAINTAIN, "")
        .unwrap();
    assert!(!blank["prompt"]
        .as_str()
        .unwrap()
        .contains("Possible starting points"));
}

#[test]
fn method_search_matches_qualified_and_unqualified_names_without_signatures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("owners.rs"),
        "impl First { fn summarize(&self) {} }\nimpl Trait for app::Second<Hidden> { fn summarize(&self) { secret(); } }",
    )
    .unwrap();
    let snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    let first = (1, "1: fn First::summarize".into());
    let second = (1, "2: fn Second::summarize".into());
    let anchors = |query| snapshot.anchors(query, &search::locations(&snapshot.files, query));
    assert_eq!(anchors("summarize"), [first, second.clone()]);
    assert_eq!(anchors("Second::summarize")[0], second);
    assert!(anchors("hidden secret").is_empty());
}

#[test]
fn declarations_favor_close_matches_across_the_snapshot_over_early_partial_hits() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let noise = (0..20)
        .map(|i| format!("fn when_report_is_empty_{i}() {{}}\n"))
        .collect::<String>();
    fs::write(root.join("a.rs"), noise).unwrap();
    fs::write(
        root.join("z.rs"),
        "struct Receipt;\nfn render_report() { /* private implementation */ }\n",
    )
    .unwrap();
    let snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    fs::write(root.join("z.rs"), "struct Later;").unwrap();
    let query = "When do we render the report for a receipt or later?";
    let ranked = search::locations(&snapshot.files, query);
    let hits = snapshot.anchors(query, &ranked);
    assert_eq!(hits.len(), 12);
    assert!(hits[..2].contains(&(2, "1: struct Receipt".into())));
    assert!(hits[..2].contains(&(2, "2: fn render_report".into())));
    assert_eq!(snapshot.anchors(query, &ranked), hits);
    let first = snapshot.anchors(query, &ranked[..1]);
    assert!(first.iter().all(|(id, _)| *id == ranked[0].0));
    let preview = snapshot.preview(query, "").unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    assert!(prompt.contains("struct Receipt"));
    assert!(!prompt.contains("private implementation") && !prompt.contains("struct Later"));
}

#[test]
fn task_correction_uses_only_a_fresh_grant_for_its_original_files() {
    use crate::desktop::{dispatch, tests::DISPATCH_TEST, SESSION};
    let _guard = DISPATCH_TEST.lock().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old\n").unwrap();
    fs::write(root.join("b.txt"), "caller expects text").unwrap();
    let (mut task, details) = pending_task(&root, true);
    let mut answers = [LOOK, SUGGEST, REPLACE].into_iter();
    let (fields, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |_, _, _| Ok(answers.next().unwrap().into()),
        )
        .unwrap();
    assert_eq!(fields["taskFiles"], details["scope"]);
    {
        let mut state = SESSION.lock().unwrap();
        state.review = review;
        state.thread.last_task = Some(task.snapshot.into_record(task.rows));
    }
    let names = json!({"op":"task_files","scope":fields["taskFiles"]});
    assert_eq!(dispatch(&names).unwrap()["names"], "a.txt\nb.txt");
    let mut revise = json!({"op":"revise","review":fields["review"],"note":"check callers","lookups":"task","taskFiles":"other"});
    assert!(dispatch(&revise).is_err());
    revise["taskFiles"] = fields["taskFiles"].clone();
    fs::write(root.join("new.txt"), "never approved").unwrap();
    fs::write(root.join("b.txt"), "unreviewed secret").unwrap();
    assert!(dispatch(&revise).is_err());
    fs::write(root.join("b.txt"), "caller expects text").unwrap();
    let first = dispatch(&revise).unwrap();
    let files = first["files"].as_str().unwrap();
    assert!(files.contains("caller expects text") && !files.contains("new.txt"));
    assert!(!first["prompt"]
        .as_str()
        .unwrap()
        .contains("caller expects text"));
    dispatch(&json!({"op":"back"})).unwrap();
    let next = dispatch(&revise).unwrap();
    assert_ne!(next["scope"], first["scope"]);
    let replay = json!({"op":"send","scope":first["scope"],"prompt":next["prompt"]});
    assert!(dispatch(&replay).unwrap_err().contains("snapshot"));
    let retry = dispatch(&revise).unwrap();
    fs::write(root.join("a.txt"), "other work").unwrap();
    let stale = json!({"op":"send","scope":retry["scope"],"prompt":retry["prompt"]});
    assert!(dispatch(&stale).unwrap_err().contains("changed"));
    dispatch(&json!({"op":"cancel"})).unwrap();
    SESSION.lock().unwrap().thread.last_task = None;
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "other work"
    );
}

#[test]
fn original_task_files_can_inform_but_never_expand_a_correction() {
    use crate::desktop::edit::Edit;
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    let original = format!("old\n{}protected\n", "kept\n".repeat(60));
    fs::write(root.join("a.txt"), &original).unwrap();
    fs::write(root.join("b.txt"), "text interface").unwrap();
    let files = Snapshot::read(&root, ".", "txt", None).unwrap();
    let mut edit = Edit::open(&root, "a.txt", "goal", "", "1").unwrap();
    edit.read_ranges = Some(vec![]);
    let (mut review, _) = edit.review_draft(REPLACE).unwrap();
    let before = review.fields();
    review.diff_only = true;
    let plain = review
        .revision(
            before["review"].as_str().unwrap(),
            "respect the interface",
            "",
        )
        .unwrap();
    let preview = files.correction_preview(&plain).unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    let target = review.retire("respect the interface".into());
    fs::write(root.join("b.txt"), "changed after preview").unwrap();
    let mut count = 0;
    let mut trace = json!({});
    let revised = draft_edit(
        target.clone(),
        prompt.to_owned(),
        DraftScope::Correction(Some(&files)),
        &mut trace,
        Instant::now(),
        |sent, _, _| {
            count += 1;
            assert!(!sent.contains("changed after preview"));
            assert!(sent.len() <= INVESTIGATION_BYTES);
            match count {
                1 => {
                    assert_eq!(sent, prompt);
                    Ok(r#"{"lookup":["read",2,1]}"#.into())
                }
                2 => {
                    assert!(sent.contains("text interface") && sent.contains("does not extend"));
                    Ok(r#"{"lookup":["read",1,62]}"#.into())
                }
                3 => {
                    assert!(sent.contains("protected"));
                    Ok("<<<<<<< SEARCH\nprotected\n=======\nno\n>>>>>>> REPLACE".into())
                }
                4 => {
                    assert!(sent.contains("Local validation failed"));
                    Ok("<<<<<<< SEARCH\nreplacement\n=======\nfixed\n>>>>>>> REPLACE".into())
                }
                _ => panic!("unexpected extra request"),
            }
        },
    )
    .unwrap();
    assert_eq!(
        revised.fields()["proposed"],
        original.replace("old", "fixed")
    );
    assert!(revised.apply(&before).is_err());
    for (action, max) in [(LOOK, 5), (r#"{"lookup":["read",3,1]}"#, 1)] {
        let mut calls = 0;
        assert!(draft_edit(
            target.clone(),
            prompt.into(),
            DraftScope::Correction(Some(&files)),
            &mut json!({}),
            Instant::now(),
            |_, _, _| {
                calls += 1;
                Ok(action.into())
            }
        )
        .is_err());
        assert_eq!(calls, max);
    }
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), original);
}

#[test]
fn unused_model_reply_is_display_only_and_does_not_trigger_a_retry() {
    use crate::desktop::edit::Edit;
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("a.txt"), "old").unwrap();
    let edit = Edit::open(tmp.path(), "a.txt", "goal", "", "").unwrap();
    let mut trace = json!({});
    let mut calls = 0;
    let reason = "I need to change another file.";
    let result = draft_edit(
        edit,
        "approved".into(),
        DraftScope::Correction(None),
        &mut trace,
        Instant::now(),
        |_, _, _| {
            calls += 1;
            Ok(reason.into())
        },
    );
    assert!(result.is_err());
    assert_eq!(calls, 1);
    assert_eq!(trace["unusedReply"], reason);
    assert_eq!(trace["evidence"], "approved");
    assert_eq!(fs::read_to_string(tmp.path().join("a.txt")).unwrap(), "old");
}

#[test]
fn reconsidering_a_review_binds_its_task_and_can_replace_the_target() {
    use crate::desktop::{dispatch, tests::DISPATCH_TEST, SESSION};
    let _guard = DISPATCH_TEST.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    fs::write(root.join("b.txt"), "caller").unwrap();
    let (mut task, details) = pending_task(&root, true);
    let mut answers = [LOOK, SUGGEST, REPLACE].into_iter();
    let (first, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |_, _, _| Ok(answers.next().unwrap().into()),
        )
        .unwrap();
    {
        let mut state = SESSION.lock().unwrap();
        state.open_threads(&root).unwrap();
        state.review = review;
        state.review.as_mut().unwrap().record_check(
            first["review"].as_str().unwrap(),
            crate::desktop::check::CheckedInputs {
                digest: "c".repeat(64),
                library_only: false,
                success: false,
                swift: false,
                standalone: None,
                parent_module: false,
            },
        );
        state.thread.last_task = Some(task.snapshot.into_record(task.rows));
    }
    let request = json!({"op":"snapshot","purpose":"task","scope":"","root":root,
        "answer":"original intent and new feedback","output":"selected diagnostic",
        "refresh":first["taskFiles"], "replaceReview":first["review"]});
    for field in [
        "replaceReview",
        "refresh",
        "root",
        "purpose",
        "carry",
        "scope",
    ] {
        let mut wrong = request.clone();
        wrong[field] = json!("wrong");
        assert!(dispatch(&wrong).is_err(), "{field}");
    }
    fs::write(root.join("extra.txt"), "private file").unwrap();
    let preview = dispatch(&request).unwrap();
    assert!(!preview["files"].as_str().unwrap().contains("extra.txt"));
    let prompt = preview["prompt"].as_str().unwrap();
    assert!(
        prompt.contains("original intent and new feedback")
            && prompt.contains("selected diagnostic")
    );
    assert!(
        !prompt.contains("prior failure")
            && !prompt.contains("frozen plan")
            && !prompt.contains("replacement")
    );
    assert!(dispatch(&json!({"op":"apply"})).is_err());
    dispatch(&json!({"op":"back"})).unwrap();
    assert_eq!(
        SESSION.lock().unwrap().review.as_ref().unwrap().fields()["review"],
        first["review"]
    );
    let fresh = dispatch(&request).unwrap();
    assert_ne!(preview["draftScope"], fresh["draftScope"]);
    let mut replacement = SESSION.lock().unwrap().investigation.take().unwrap();
    assert!(replacement.rechecks.contains("Project tests"));
    let mut answers = [
        r#"{"lookup":["read",2,1]}"#,
        r#"{"file":2,"line":1,"change":"fix the caller","reason":"verified"}"#,
        "<<<<<<< SEARCH\ncaller\n=======\nfixed\n>>>>>>> REPLACE",
    ]
    .into_iter();
    let (second, review) = replacement
        .run(
            fresh["prompt"].as_str().unwrap(),
            fresh["draftScope"].as_str().unwrap(),
            |request, _, _| {
                assert!(!request.contains("private file"));
                Ok(answers.next().unwrap().into())
            },
        )
        .unwrap();
    assert_ne!(second["review"], first["review"]);
    assert_eq!(second["proposed"], "fixed");
    assert!(second["checkWarning"]
        .as_str()
        .unwrap()
        .contains("Project tests"));
    assert!(replacement.into_record().rechecks.is_empty());
    assert!(review.unwrap().apply(&first).is_err());
    dispatch(&json!({"op":"back"})).unwrap();
    let renewed = dispatch(&request).unwrap();
    fs::write(root.join("a.txt"), "later edit").unwrap();
    let stale = json!({"op":"send","scope":renewed["draftScope"],"prompt":renewed["prompt"]});
    assert!(dispatch(&stale).unwrap_err().contains("changed"));
    dispatch(&json!({"op":"cancel"})).unwrap();
    SESSION.lock().unwrap().thread.last_task = None;
    assert_eq!(
        fs::read_to_string(root.join("a.txt")).unwrap(),
        "later edit"
    );
    assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "caller");
}

#[test]
fn proposal_format_recovery_uses_only_completed_evidence_and_the_existing_grant() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    fs::write(root.join("b.txt"), "never requested").unwrap();
    for grant in ["scope", "draftScope"] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let prompt = details["prompt"].as_str().unwrap();
        let scope = details[grant].as_str().unwrap();
        let malformed =
            r#"{"file":1,"line":"wrong","change":"discarded payload","reason":"guess"}"#;
        let (result, review) = task
            .run(prompt, scope, |prompt, activity, format| {
                calls += 1;
                assert!(prompt.len() <= INVESTIGATION_BYTES);
                assert!(
                    !prompt.contains("discarded payload") && !prompt.contains("never requested")
                );
                let response = match calls {
                    1 => LOOK,
                    2 => malformed,
                    3 => {
                        assert_eq!(format, Reply::Json);
                        assert!(activity.contains("proposal format"));
                        assert!(prompt.starts_with("No more lookups"));
                        assert!(prompt.contains("old") && prompt.contains("engineer intent"));
                        SUGGEST
                    }
                    4 if grant == "draftScope" => REPLACE,
                    _ => panic!("extra request"),
                };
                Ok(response.into())
            })
            .unwrap();
        if grant == "draftScope" {
            assert_eq!(review.unwrap().fields()["proposed"], "replacement");
        } else {
            assert!(review.is_none());
            assert_eq!(result["suggestedFile"], "a.txt");
        }
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "old");
    }
}

#[test]
fn proposal_format_recovery_never_opens_another_lookup_or_overrides_a_refusal() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    let bad = r#"{"edits":"discarded payload","reason":""}"#;
    for (reply, limit) in [
        (bad, 3),
        (r#"{"lookup":["find","x"],"lookup":["read",1,1]}"#, 2),
        (r#"{"lookup":["read",1,1],"reason":"unexpected"}"#, 2),
        (r#"{"command":"example"}"#, 2),
        (r#"{"blocked":"not enough evidence"}"#, 2),
        (r#"{"blocked":"no","file":1}"#, 2),
    ] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let result = task.run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |_, _, _| {
                calls += 1;
                assert!(calls <= limit);
                Ok(match calls {
                    1 => LOOK,
                    2 => reply,
                    _ => LOOK,
                }
                .into())
            },
        );
        assert_eq!(calls, limit);
        if let Ok((value, review)) = result {
            assert!(review.is_none());
            assert_eq!(value["reply"], "not enough evidence");
        }
    }
}

#[test]
fn a_draft_refusal_with_an_explanation_remains_a_refusal() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    let (mut task, details) = pending_task(&root, true);
    let mut replies = [
        LOOK,
        SUGGEST,
        "{\"blocked\":\"missing example\"}\n\nWhy: insufficient evidence",
    ]
    .into_iter();
    let (result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |_, _, _| Ok(replies.next().unwrap().into()),
        )
        .unwrap();
    assert!(review.is_none());
    assert!(result["reply"]
        .as_str()
        .unwrap()
        .contains("stopped drafting · missing example"));
}

#[test]
fn invalid_proposal_cannot_extend_the_final_round_or_start_without_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    for stop in [1, REQUESTS - 1, REQUESTS] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let outcome = task.run(
            details["prompt"].as_str().unwrap(),
            details["scope"].as_str().unwrap(),
            |_, _, _| {
                calls += 1;
                assert!(calls <= REQUESTS);
                Ok(if calls < stop {
                    LOOK
                } else {
                    r#"{"change":"missing fields"}"#
                }
                .into())
            },
        );
        assert!(matches!(outcome,Err(reason) if reason.contains("invalid proposal fields")));
        assert_eq!(calls, if stop == 1 { 1 } else { REQUESTS });
    }
}

#[test]
fn draft_groups_independent_searches_over_the_frozen_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    fs::write(
        root.join("b.txt"),
        "fn reusable() { true }\ncheck.run(42)\nconst TASK_RESULT: bool = true;",
    )
    .unwrap();
    let (mut task, details) = pending_task(&root, true);
    let group = r#"{"lookup":["find","fn reusable"]}

{"lookup":["find",".run("]}

{"lookup":["find","TASK_RESULT"]}"#;
    let mut calls = 0;
    let (result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |request, activity, _| {
                calls += 1;
                assert!(request.len() <= MAX_PROMPT);
                assert!(!request.contains("later work"));
                let reply = match calls {
                    1 => LOOK,
                    2 => SUGGEST,
                    3 => {
                        fs::write(root.join("b.txt"), "later work").unwrap();
                        group
                    }
                    4 => {
                        assert!(
                            request.contains("fn reusable()")
                                && request.contains("check.run(42)")
                                && request.contains("const TASK_RESULT")
                        );
                        assert_eq!(activity.matches("Search").count(), 3);
                        assert!(!activity.contains("reusable"));
                        REPLACE
                    }
                    _ => panic!("unexpected extra request"),
                };
                Ok(reply.into())
            },
        )
        .unwrap();
    assert_eq!(calls, 4);
    assert_eq!(result["proposed"], "replacement");
    assert!(review.is_some());
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "old");
}

#[test]
fn mixed_or_invalid_draft_lookups_never_release_a_partial_result() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    fs::write(root.join("b.txt"), "sensitive neighbor").unwrap();
    let first = r#"{"lookup":["read",2,1]}"#;
    let excess = [LOOK; 4].join("\n");
    for invalid in [
        r#"{"lookup":["read",3,1]}"#,
        r#"{"lookup":["read",1,1],"lookup":["find","old"]}"#,
        r#"{"lookup":["read",1,1],"extra":true}"#,
        r#"{"command":"ignored"}"#,
        r#"{"blocked":"unsupported"}"#,
        r#"{"lookup":["read",0,1]}"#,
        r#"[["read",1,1]]"#,
        r#"{"lookup":["read",1,1]"#,
        "trailing prose",
        REPLACE,
        SUGGEST,
        &excess,
    ] {
        let (mut task, details) = pending_task(&root, true);
        let group = format!("{first}\n{invalid}");
        let mut replies = [LOOK, SUGGEST, &group].into_iter();
        let (result, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |_, _, _| Ok(replies.next().expect("unapproved follow-up").into()),
            )
            .unwrap();
        assert!(review.is_none(), "{invalid}");
        assert!(!result["evidence"]
            .as_str()
            .unwrap()
            .contains("sensitive neighbor"));
        assert!(!result["activity"].as_str().unwrap().contains("Read b.txt"));
    }
}

#[test]
fn grouped_draft_reads_only_extend_returned_target_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let original = format!(
        "old\n{}included\n{}clipped\nsearch only\n",
        "filler\n".repeat(2500),
        "z".repeat(900)
    );
    fs::write(root.join("a.txt"), &original).unwrap();
    fs::write(root.join("b.txt"), "other file").unwrap();
    let group = r#"{"lookup":["read",1,2502]}
{"lookup":["read",2,1]}
{"lookup":["find","search only"]}"#;
    for line in ["included", "clipped", "search only"] {
        let (mut task, details) = pending_task(&root, true);
        let mut calls = 0;
        let (result, review) = task
            .run(
                details["prompt"].as_str().unwrap(),
                details["draftScope"].as_str().unwrap(),
                |prompt, _, _| {
                    calls += 1;
                    assert!(prompt.len() <= MAX_PROMPT);
                    match calls {
                        1 => Ok(LOOK.into()),
                        2 => Ok(SUGGEST.into()),
                        3 => Ok(group.into()),
                        4 => {
                            assert!(
                                prompt.contains("included") && prompt.contains("Result truncated.")
                            );
                            assert!(
                                prompt.contains("other file") && prompt.contains("search only")
                            );
                            assert!(!prompt.contains("clipped"));
                            Ok(format!(
                                "<<<<<<< SEARCH\n{line}\n=======\nchanged\n>>>>>>> REPLACE"
                            ))
                        }
                        _ => Ok(r#"{"blocked":"outside scope"}"#.into()),
                    }
                },
            )
            .unwrap();
        assert_eq!(review.is_some(), line == "included", "{line}");
        if review.is_some() {
            assert_eq!(result["proposed"], original.replace("included", "changed"));
        }
    }
}

#[test]
fn task_correction_groups_do_not_expand_scope_or_buy_more_turns() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let source = format!("old\n{}hidden\n", "filler\n".repeat(100));
    fs::write(root.join("a.txt"), &source).unwrap();
    fs::write(root.join("b.txt"), "reference").unwrap();
    let group = r#"{"lookup":["read",1,102]}
{"lookup":["read",2,1]}"#;
    let files = Snapshot::read(&root, ".", "txt", None).unwrap();
    let mut review = crate::desktop::edit::Edit::open(&root, "a.txt", "goal", "", "1")
        .unwrap()
        .review_draft(REPLACE)
        .unwrap()
        .0;
    let fields = review.fields();
    let request = review
        .revision(fields["review"].as_str().unwrap(), "fix", "")
        .unwrap();
    let target = review.retire("fix".into());
    for (allowed, limit) in [(false, 1), (true, draft::DRAFT_REQUESTS)] {
        let mut count = 0;
        let scope = draft::DraftScope::Correction(allowed.then_some(&files));
        let result = draft_edit(
            target.clone(),
            request.clone(),
            scope,
            &mut json!({}),
            Instant::now(),
            |prompt, _, _| {
                count += 1;
                assert!(count <= limit);
                if count > 1 {
                    assert!(
                        prompt.contains("reference")
                            && prompt.contains("hidden")
                            && !prompt.contains("these original lines are editable")
                    );
                }
                Ok(group.into())
            },
        );
        assert!(result.is_err());
        assert_eq!(count, limit);
    }
    let mut replies = [
        group,
        "<<<<<<< SEARCH\nhidden\n=======\nchanged\n>>>>>>> REPLACE",
        r#"{"blocked":"stop"}"#,
    ]
    .into_iter();
    assert!(draft_edit(
        target,
        request,
        draft::DraftScope::Correction(Some(&files)),
        &mut json!({}),
        Instant::now(),
        |_, _, _| Ok(replies.next().unwrap().into())
    )
    .is_err());
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), source);
}

#[test]
fn one_interruption_grant_spans_investigation_and_both_drafts() {
    use crate::chat::stream::Failure;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(root.join(name), "old\n").unwrap();
    }
    for mode in [
        "off",
        "investigation",
        "second draft",
        "twice",
        "stale",
        "stop",
    ] {
        let (mut task, details) = pending_task(&root, true);
        task.snapshot.allow_related = true;
        if mode != "off" {
            task.retry_interrupted = true;
        }
        let mut step = 0;
        let mut log = String::new();
        let mut interrupted = None;
        let result = task.run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |request, update, format| {
                log.push_str(update);
                if let Some((earlier, mode)) = interrupted.take() {
                    assert_eq!(request, earlier);
                    assert_eq!(format, mode);
                    assert!(update.contains("Retry"));
                } else {
                    step += 1;
                    if step == 2 && mode == "stop" {
                        return Err("Stopped.".into());
                    }
                    if matches!((step, mode), (2,"investigation"|"twice"|"off") | (5,"second draft"|"twice"|"stale")) {
                        if mode == "stale" { fs::write(root.join("b.txt"), "later work").unwrap(); }
                        interrupted = Some((request.to_owned(), format));
                        return Err(Failure::Interrupted("interrupted".into()));
                    }
                }
                Ok(match step {
                    1 => LOOK.into(),
                    2 => r#"{"lookup":["read",2,1]}"#.into(),
                    3 => r#"{"reason":"both","edits":[{"file":1,"line":1,"change":"first"},{"file":2,"line":1,"change":"second"}]}"#.into(),
                    4 => REPLACE.into(),
                    5 => { assert!(request.contains("+replacement")); REPLACE.replace("replacement","other") },
                    _ => panic!("unexpected send"),
                })
            },
        );
        if matches!(mode, "off" | "stop") {
            assert!(result.is_err() && step == 2 && !log.contains("Retry"));
            continue;
        }
        let (fields, review) = result.unwrap();
        assert_eq!(fields["activity"], log);
        assert_eq!(log.matches("Retry").count(), usize::from(mode != "stale"));
        if mode == "stale" {
            assert_eq!(
                fs::read_to_string(root.join("b.txt")).unwrap(),
                "later work"
            );
            fs::write(root.join("b.txt"), "old\n").unwrap();
        }
        if matches!(mode, "twice" | "stale") {
            assert!(review.is_none() && interrupted.is_some());
        } else {
            assert!(review.is_some() && fields["companions"].as_str().unwrap().contains("+other"));
        }
        assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "old\n");
    }
}

#[test]
fn repeats_use_remaining_slots_and_preserve_final_answer_mode() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "old").unwrap();
    for fault in [1, REQUESTS - 1, REQUESTS] {
        let (mut task, details) = pending_task(&root, true);
        task.retry_interrupted = true;
        let mut calls = 0;
        let result = task.run(
            details["prompt"].as_str().unwrap(),
            details["scope"].as_str().unwrap(),
            |_, _, _| {
                calls += 1;
                if calls == fault {
                    return Err(Failure::Interrupted("offline".into()));
                }
                Ok(if calls == REQUESTS { SUGGEST } else { LOOK }.into())
            },
        );
        assert_eq!(calls, if fault == 1 { REQUESTS } else { fault });
        assert_eq!(result.is_ok(), fault == 1);
    }

    let (mut task, details) = pending_task(&root, false);
    task.retry_interrupted = true;
    let mut calls = 0;
    let mut first = String::new();
    let (result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["scope"].as_str().unwrap(),
            |prompt, _, reply| {
                calls += 1;
                match calls {
                    1 => Ok(LOOK.into()),
                    2 => Ok(r#"{"finish":true}"#.into()),
                    3 => {
                        assert_eq!(reply, Reply::Text);
                        first = prompt.to_owned();
                        Err(Failure::Interrupted("offline".into()))
                    }
                    4 => {
                        assert_eq!(reply, Reply::Text);
                        assert_eq!(prompt, first);
                        Ok("final answer".into())
                    }
                    _ => panic!(),
                }
            },
        )
        .unwrap();
    assert_eq!(result["reply"], "final answer");
    assert!(review.is_none());
}

#[test]
fn follow_up_hint_requires_every_saved_file_in_the_new_grant_with_identical_bytes() {
    use crate::desktop::edit::{Applied, Companion};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "// alpha\n").unwrap();
    fs::write(root.join("b.rs"), "// beta\n").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    snapshot.purpose = Purpose::Task;
    let write = Applied {
        root: root.clone(),
        id: "receipt".into(),
        project: snapshot.project,
        file: "b.rs".into(),
        digest: crate::sha256_hex(b"// beta\n"),
        related: vec![Companion {
            file: "a.rs".into(),
            digest: crate::sha256_hex(b"// alpha\n"),
        }],
        checked: vec![],
    };
    let hint = |snapshot: &Snapshot, write: &Applied| {
        let mut details = snapshot.preview_mode("follow up", "", true).unwrap();
        snapshot.recent_change(&root, write, &mut details);
        details
    };
    let fresh = hint(&snapshot, &write);
    assert_eq!(fresh["recentChange"], "b.rs\na.rs");
    assert!(fresh["prompt"]
        .as_str()
        .unwrap()
        .contains("file numbers [2,1]"));
    let mut unrelated = write.clone();
    unrelated.project.1 ^= 1;
    assert!(hint(&snapshot, &unrelated)["recentChange"].is_null());
    snapshot.files[0].1.push(' ');
    assert!(hint(&snapshot, &write)["recentChange"].is_null());
    snapshot.files.remove(0);
    let narrow = hint(&snapshot, &write);
    assert!(narrow["recentChange"].is_null());
    assert!(!narrow["prompt"].as_str().unwrap().contains("a.rs"));
}

fn iterative_task(root: &Path, related: bool) -> (Pending, String, String) {
    iterative_task_with_output(root, related, "")
}

fn iterative_task_with_output(
    root: &Path,
    related: bool,
    output: &str,
) -> (Pending, String, String) {
    let mut snapshot = Snapshot::read(root, ".", "rs", None).unwrap();
    assert!(snapshot.preview_mode("goal", "", true).is_err());
    snapshot.purpose = Purpose::Task;
    snapshot.allow_related = related;
    let mut details = snapshot.preview_mode("goal", output, true).unwrap();
    assert_eq!(details["investigationBytes"], TASK_BYTES.to_string());
    let task = Pending::new(
        snapshot,
        Evidence::default(),
        &mut details,
        root.into(),
        "goal",
        output,
        String::new(),
    );
    assert!(!task.accepts(details["scope"].as_str().unwrap()));
    (
        task,
        details["prompt"].as_str().unwrap().into(),
        details["draftScope"].as_str().unwrap().into(),
    )
}

const STAGE: &str =
    r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn added() {"]}]}"#;
const FINISH: &str = r#"{"finish":"Change both APIs. Check the project."}"#;

#[test]
fn project_access_does_not_require_mapping_the_whole_tree_into_each_request() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for i in 1..=300 {
        fs::write(
            root.join(format!("client_component_{i:03}.rs")),
            "fn before() {}\n",
        )
        .unwrap();
    }
    fs::write(root.join("binary.rs"), [0xff]).unwrap();
    fs::write(root.join("windows.rs"), "one\r\n").unwrap();
    let mut names = catalog::Catalog::list(&root, ".", "").unwrap();
    let grant = names.project_choices("Update the handler");
    assert_eq!(grant, 302);
    let approved = json!((1..=302).collect::<Vec<_>>()).to_string();
    let mut snap = names.project_snapshot(&root).unwrap();
    assert_eq!(snap.files.len(), 300);
    assert_eq!(snap.files[299].0, "client_component_300.rs");
    let goal = "Update the handler";
    snap.purpose = Purpose::Discovery;
    let discovery = snap.preview(goal, "").unwrap();
    assert!(discovery["prompt"]
        .as_str()
        .unwrap()
        .contains("Search all 300"));
    snap.purpose = Purpose::Task;
    let mut details = snap.preview_mode(goal, "", true).unwrap();
    let prompt = details["prompt"].as_str().unwrap();
    assert!(prompt.len() < MAX_PROMPT / 2 && !prompt.contains("client_component_300"));
    let (page, _) = Snapshot::lookup(
        &snap.files,
        &[json!("paths"), json!("")],
        &mut Evidence::default(),
    )
    .unwrap();
    assert!(page.len() <= LOOKUP_BYTES && page.contains("Continue from file"));
    let mut evidence = Evidence::default();
    for action in [
        json!(["paths", "", 0]),
        json!(["paths", "", 301]),
        json!(["paths", "", 1, 2]),
    ] {
        assert!(Snapshot::lookup(&snap.files, action.as_array().unwrap(), &mut evidence).is_err());
    }
    let (last, _) = Snapshot::lookup(
        &snap.files,
        &[json!("paths"), json!("CLIENT"), json!(300)],
        &mut evidence,
    )
    .unwrap();
    assert_eq!(last, "[300,\"client_component_300.rs\",1]\n");
    assert!(evidence.excerpts.is_empty());
    let mut task = Pending::new(
        snap,
        evidence,
        &mut details,
        root.clone(),
        goal,
        "",
        String::new(),
    );
    let change =
        r#"{"edit":300,"version":0,"spans":[{"first":1,"last":1,"lines":["fn after() {}"]}]}"#;
    let mut actions = [
        r#"{"lookup":["paths","component_300"]}"#,
        change,
        r#"{"lookup":["read",300,1]}"#,
        change,
        FINISH,
    ]
    .into_iter()
    .enumerate();
    let (result, _) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |sent, _, _| {
                let (i, action) = actions.next().unwrap();
                if i == 1 {
                    assert!(sent.contains("client_component_300") && !sent.contains("fn before"));
                } else if i == 2 {
                    assert!(sent.contains("Edit rejected"));
                }
                Ok(action.into())
            },
        )
        .unwrap();
    assert_eq!(result["proposed"], "fn after() {}\n");
    assert_eq!(
        fs::read_to_string(root.join("client_component_300.rs")).unwrap(),
        "fn before() {}\n"
    );
    fs::write(root.join("binary.rs"), "real text").unwrap();
    assert!(names.project_snapshot(&root).is_err());
    let mut manual = catalog::Catalog::list(&root, ".", "").unwrap();
    manual.local_choices();
    assert!(manual.read(&root, manual.id(), &approved).is_err());
}

#[test]
fn repeated_lookups_prompt_a_change_of_approach_without_stopping_real_work() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n// next\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task
        .run(&prompt, &scope, |sent, _, _| {
            calls += 1;
            assert_eq!(sent.contains("Reconsider the approach"), calls == 4);
            Ok(match calls {
                1 | 2 => r#"{"lookup":["read",1,1,1]}"#.into(),
                3 => r#"{"lookup":["find","absent"]}"#.into(),
                4 => r#"{"lookups":[["find","absent"],["read",1,2]]}"#.into(),
                5..=26 => json!({"edit":1,"version":calls-5,"spans":[{"first":1,"last":1,
                "lines":[format!("fn step_{calls}() {{}}")]}]})
                .to_string(),
                27 => FINISH.into(),
                _ => panic!("unexpected turn"),
            })
        })
        .unwrap();
    assert_eq!(fields["proposed"], "fn step_26() {}\n// next\n");
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n// next\n"
    );
}

#[test]
fn an_early_test_request_cannot_create_its_own_permission() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    task.enable_steering(&scope).unwrap();
    let mut actions = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#,
        r#"{"test":true,"note":"claiming permission"}"#,
        FINISH,
    ]
    .into_iter();
    let (fields, _) = task
        .run(&prompt, &scope, |_, _, _| {
            Ok(actions.next().unwrap().into())
        })
        .unwrap();
    assert!(actions.next().is_none());
    assert!(fields["activity"]
        .as_str()
        .unwrap()
        .contains("Invalid action discarded"));
    assert!(fields["taskCheck"].is_null() && fields["taskTested"].is_null());
    assert!(!fields.to_string().contains("claiming permission"));
}

#[test]
fn only_a_submitted_change_can_request_a_supported_check_without_running_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let edit = r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#;
    let submit = |replies: &[&str], previous_failure: bool| {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        if previous_failure {
            task.rechecks.insert("Project tests".into());
        }
        let mut replies = replies.iter();
        let (fields, review) = task
            .run(&prompt, &scope, |_, _, _| {
                Ok(replies.next().unwrap().to_string())
            })
            .unwrap();
        assert!(replies.next().is_none());
        assert_eq!(fields["proposed"], "fn new() {}\n");
        assert_eq!(
            fs::read_to_string(root.join("a.rs")).unwrap(),
            "fn old() {}\n"
        );
        assert!(review.unwrap().fields().get("requestedCheck").is_none());
        fields
    };
    let checked = format!(
        r#"{},"summary":"Ready","check":"library"}}"#,
        edit.trim_end_matches('}')
    );
    let fields = submit(&[LOOK, &checked], false);
    assert_eq!(fields["requestedCheck"], "library");
    assert!(fields["activity"]
        .as_str()
        .unwrap()
        .contains("No check run"));
    assert!(submit(&[LOOK, &checked], true)["requestedCheck"].is_null());
    let finish = r#"{"finish":"Verify both APIs","check":"project"}"#;
    assert_eq!(
        submit(&[LOOK, edit, finish], false)["requestedCheck"],
        "project"
    );
    let wrong = r#"{"finish":"Verify","check":"swift"}"#;
    assert!(submit(&[LOOK, edit, wrong], false)["requestedCheck"].is_null());
    let invalid = r#"{"finish":"Run","check":"other"}"#;
    let fields = submit(&[LOOK, edit, invalid, FINISH], false);
    assert!(fields["requestedCheck"].is_null());
    assert!(fields["activity"]
        .as_str()
        .unwrap()
        .contains("Invalid action"));
}

#[test]
fn iterative_task_revisits_a_draft_after_inspecting_a_second_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn use_old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, true);
    task.rechecks.insert("Project tests".into());
    let mut replies = [
        LOOK, STAGE,
        r#"{"lookup":["read",2,1]}"#,
        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn use_added() { added() }"]}]}"#,
        LOOK, STAGE,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn added() {}"]}]}"#,
        FINISH,
    ].into_iter().enumerate();
    let (fields, review) = task
        .run(&prompt, &scope, |sent, _, kind| {
            let (i, reply) = replies.next().unwrap();
            assert_eq!(kind, if i == 0 { Reply::Json } else { Reply::Draft });
            assert!(sent.starts_with(&prompt) && sent.len() <= INVESTIGATION_BYTES);
            match i {
                2 => assert!(sent.contains("failed to parse")),
                5 => assert!(
                    sent.contains("Read file 1 version 1")
                        && sent.contains(r#"[1,"fn added() {"]"#)
                ),
                6 => assert!(sent.contains("Edit rejected")),
                7 => {
                    assert!(sent.contains("File 1 version 2") && sent.contains("File 2 version 1"))
                }
                _ => (),
            }
            Ok(reply.into())
        })
        .unwrap();
    assert!(replies.next().is_none());
    assert_eq!(fields["proposed"], "fn added() {}\n");
    assert_eq!(
        serde_json::from_str::<Value>(fields["companions"].as_str().unwrap()).unwrap()[0]
            ["proposed"],
        "fn use_added() { added() }\n"
    );
    assert!(review
        .unwrap()
        .unresolved_checks()
        .contains("Project tests"));
    assert!(task
        .rows
        .excerpts
        .iter()
        .all(|row| !row.text.contains("added")));
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("b.rs")).unwrap(),
        "fn use_old() {}\n"
    );
}

#[test]
fn iterative_authority_requires_current_reads_and_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    fs::write(root.join("b.rs"), "fn private() {}").unwrap();
    let (mut single, prompt, scope) = iterative_task(&root, false);
    let mut sequence = [
        LOOK,
        STAGE,
        r#"{"lookup":["read",2,1]}"#,
        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#,
    ]
    .into_iter();
    let (partial, review) = single
        .run(&prompt, &scope, |sent, _, _| {
            if let Some(next) = sequence.next() {
                return Ok(next.into());
            }
            assert!(sent.contains("Edit rejected") && sent.contains("fn added()"));
            Err("Stopped".into())
        })
        .unwrap();
    assert_eq!(partial["interruption"], "Stopped");
    assert!(review.unwrap().proposed_hashes().keys().eq(["a.rs"]));
    for script in [
        vec![r#"{"lookup":["find","old"]}"#, STAGE, FINISH],
        vec![LOOK, r#"{"finish":"ok","command":"run"}"#],
        vec![LOOK, r#"{"finish":"ok","finish":"duplicate"}"#],
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut actions = script.into_iter();
        assert!(task
            .run(&prompt, &scope, |_, _, _| actions
                .next()
                .map(String::from)
                .ok_or_else(|| "Stopped".into()))
            .is_err());
        assert!(actions.next().is_none());
    }
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    assert!(task
        .run(&prompt, &scope, |sent, _, _| {
            calls += 1;
            assert!(!sent.contains("private()"));
            if calls == 2 {
                fs::write(root.join("a.rs"), "fn private() {}").unwrap();
            }
            Ok(if calls == 1 { LOOK } else { STAGE }.into())
        })
        .is_err());
    assert_eq!(calls, 2);
}

#[test]
fn shifted_reads_keep_unique_lines_in_context_and_editable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("a.rs"),
        format!("fn old() {{}}\n{}", "// long line here\n".repeat(800)),
    )
    .unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task
        .run(&prompt, &scope, |sent, _, _| {
            calls += 1;
            assert!(sent.len() <= INVESTIGATION_BYTES);
            Ok(match calls {
                1..=11 => json!({"lookup":["read",1,calls]}).to_string(),
                12 => {
                    assert!(sent.contains("fn old()"));
                    assert_eq!(sent.matches(r#"[40,"// long line here"]"#).count(), 1);
                    STAGE.into()
                }
                13 => FINISH.into(),
                _ => panic!("unexpected turn"),
            })
        })
        .unwrap();
    assert!(fields["proposed"]
        .as_str()
        .unwrap()
        .starts_with("fn added()"));
}

#[test]
fn a_small_edit_refreshes_its_neighborhood_instead_of_replaying_a_whole_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let text = (1..=160)
        .map(|i| format!("// context row {i}\n"))
        .collect::<String>();
    fs::write(root.join("a.rs"), text).unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task.run(&prompt, &scope, |sent, _, _| {
        calls += 1;
        Ok(match calls {
            1 => r#"{"lookup":["read",1,1,160]}"#.into(),
            2 => {
                assert!(sent.contains("// context row 160"));
                r#"{"edit":1,"version":0,"spans":[{"first":80,"last":80,"lines":["// changed"]}]}"#.into()
            }
            3 => {
                assert_eq!(sent.matches(r#","// "#).count(), 9);
                assert!(sent.contains(r#"[80,"// changed"]"#));
                assert!(sent.contains(r#"[81,"// context row 81"]"#));
                assert!(!sent.contains("// context row 160"));
                r#"{"edit":1,"version":1,"spans":[{"first":160,"last":160,"lines":["// expired"]}]}"#.into()
            }
            4 => {
                assert!(sent.contains("Edit rejected"));
                r#"{"lookup":["read",1,160,160]}"#.into()
            }
            5 => r#"{"edit":1,"version":1,"spans":[{"first":160,"last":160,"lines":["// fresh"]}],"finish":"Ready"}"#.into(),
            _ => panic!("unexpected request"),
        })
    }).unwrap();
    assert!(fields["proposed"].as_str().unwrap().ends_with("// fresh\n"));
}

#[test]
fn an_edit_to_a_later_read_stays_visible_and_editable_after_lines_shift() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let source = (1..=11)
        .map(|n| format!("// row {n}\n"))
        .collect::<String>();
    fs::write(root.join("a.rs"), &source).unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task.run(&prompt, &scope, |sent, _, _| {
        calls += 1;
        Ok(match calls {
            1 => r#"{"lookups":[["read",1,1,1],["read",1,3,3],["read",1,5,5],["read",1,7,7]]}"#.into(),
            2 => r#"{"lookups":[["read",1,9,9],["read",1,11,11]]}"#.into(),
            3 => r#"{"edit":1,"version":0,"spans":[{"first":11,"last":11,"lines":["// last"]},{"first":1,"last":1,"lines":["// top","// added"]}]}"#.into(),
            4 => {
                assert!(sent.contains(r#"[12,"// last"]"#));
                assert_eq!(sent.matches("Read file 1 version 1").count(), 2);
                assert!(!sent.contains("edit 1, version 0"));
                assert!(sent.contains("edit 1, version 1, ranges [[1,2],"));
                assert!(sent.contains("[12,12]]"));
                r#"{"edit":1,"version":1,"spans":[{"first":11,"last":12,"lines":["// over gap"]}]}"#.into()
            }
            5 => {
                assert!(sent.contains("Edit rejected"));
                r#"{"edit":1,"version":1,"spans":[{"first":12,"last":12,"lines":["// fixed"]}],"summary":"Done"}"#.into()
            }
            _ => panic!("unexpected turn")
        })
    }).unwrap();
    assert!(fields["proposed"]
        .as_str()
        .unwrap()
        .ends_with("// row 10\n// fixed\n"));
    assert_eq!(fs::read_to_string(root.join("a.rs")).unwrap(), source);
}

#[test]
fn overlapping_reads_preserve_the_tail_without_enabling_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("a.rs"),
        "// first\n// unseen\n// left\n// shared\n// tail\n",
    )
    .unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let edit = |first: usize, last: usize| {
        json!({"edit":1,"version":0,"spans":[{"first":first,"last":last,"lines":["// changed"]}]})
            .to_string()
    };
    let (fields, _) = task
        .run(&prompt, &scope, |sent, _, _| {
            calls += 1;
            Ok(match calls {
                1 => r#"{"lookups":[["read",1,1,1],["read",1,4,5],["read",1,3,4]]}"#.into(),
                2 => {
                    assert_eq!(sent.matches("// shared").count(), 1);
                    assert!(!sent.contains("// unseen"));
                    edit(2, 2)
                }
                3 => {
                    assert!(sent.contains("Edit rejected"));
                    edit(3, 5)
                }
                4 => FINISH.into(),
                _ => panic!("unexpected turn"),
            })
        })
        .unwrap();
    assert_eq!(fields["proposed"], "// first\n// unseen\n// changed\n");
}

#[test]
fn iterative_task_drops_expired_reads_and_bounds_retries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("a.rs"),
        format!("fn old() {{}}\n{}", "// long line here\n".repeat(5200)),
    )
    .unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    task.retry_interrupted = true;
    let mut calls = 0;
    assert!(task
        .run(&prompt, &scope, |sent, _, _| {
            calls += 1;
            assert!(sent.len() <= TASK_BYTES);
            if calls == 13 {
                assert!(sent.len() > INVESTIGATION_BYTES);
                assert!(sent.contains("fn old()"));
            }
            match calls {
                1 => Err(Failure::Interrupted("broken stream".into())),
                2 => Ok(r#"{"lookup":["read",1,1],"note":"Check the original function."}"#.into()),
                20 => {
                    assert!(!sent.contains("fn old()"));
                    assert!(sent.contains("Check the original function."));
                    assert!(sent.contains("Earlier reads now out of context"));
                    assert!(!sent.contains("edit 1, version 0, ranges [[1,"));
                    assert!(sent.contains("[1,1,"));
                    Ok(STAGE.into())
                }
                21 => {
                    assert!(sent.contains("Edit rejected"));
                    Ok(LOOK.into())
                }
                22 => {
                    assert!(sent.contains("fn old()"));
                    assert!(!sent.contains("[1,1,"));
                    Ok(STAGE.into())
                }
                23 => {
                    assert!(!sent.contains("Earlier reads now out of context"));
                    Ok(r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn old() {}"]}]}"#.into())
                }
                _ => Ok(json!({"lookup":["read",1,1+(calls-2)*250]}).to_string()),
            }
        })
        .is_err());
    assert_eq!(calls, agent::TURNS);
}

#[test]
fn interrupted_work_resumes_from_exact_bytes_without_restoring_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut actions = [LOOK, STAGE].into_iter();
    let (partial, staged) = task
        .run(&prompt, &scope, |_, _, _| {
            actions
                .next()
                .map(String::from)
                .ok_or_else(|| Failure::Stopped("Transport failed".into()))
        })
        .unwrap();
    assert_eq!(partial["interrupted"], "yes");
    assert!(partial["checkWarning"]
        .as_str()
        .unwrap()
        .contains("Unfinished"));
    assert!(partial["explanation"].is_null());
    let staged = staged.unwrap();
    let (mut interrupted, prompt, grant) = iterative_task(&root, false);
    let mut details = json!({"prompt":prompt});
    interrupted.resume(&staged, &mut details).unwrap();
    interrupted.previous = Some(staged.proposed_hashes());
    let result = interrupted.run(details["prompt"].as_str().unwrap(), &grant, |_, _, _| {
        Err(Failure::Stopped("Provider error".into()))
    });
    assert!(matches!(result, Err(message) if message == "Provider error"));
    let (mut same, initial, grant) = iterative_task(&root, false);
    let mut original = json!({"prompt":initial});
    // A live task cannot exchange its existing edit limits for a new list.
    assert!(same
        .resume_selected(&staged, &mut original)
        .unwrap_err()
        .contains("original task list"));
    same.resume(&staged, &mut original).unwrap();
    let previous = staged.proposed_hashes();
    same.previous = Some(previous.clone());
    let (identical, review) = same
        .run(original["prompt"].as_str().unwrap(), &grant, |_, _, _| {
            Ok(FINISH.into())
        })
        .unwrap();
    assert_eq!(identical["unchanged"], "yes");
    assert_eq!(identical["proposed"], partial["proposed"]);
    let mut incomplete = identical.clone();
    incomplete["unchanged"] = Value::Null;
    assert!(review.unwrap().apply(&incomplete).is_err());
    let mut missing = partial.clone();
    missing["checkWarning"] = Value::Null;
    let (mut next, initial, grant) = iterative_task(&root, false);
    let mut details = json!({"prompt":initial});
    next.resume(&staged, &mut details).unwrap();
    next.previous = Some(previous);
    let prompt = details["prompt"].as_str().unwrap();
    assert!(prompt.contains("File 1 version 1") && prompt.contains("added()"));
    assert!(details["files"].as_str().unwrap().contains("Draft · a.rs"));
    assert!(!next.accepts(&scope));
    let change =
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn fixed() {}"]}]}"#;
    let mut replies = [change, LOOK, change, FINISH].into_iter().enumerate();
    let (fields, review) = next
        .run(prompt, &grant, |sent, _, _| match replies.next().unwrap() {
            (0, reply) => {
                assert_eq!(sent, prompt);
                Ok(reply.into())
            }
            (1, reply) => {
                assert!(sent.contains("Read file 1 first"));
                Ok(reply.into())
            }
            (3, reply) => {
                assert!(!sent.contains("fn added()") && sent.contains("fn fixed()"));
                Ok(reply.into())
            }
            (_, reply) => Ok(reply.into()),
        })
        .unwrap();
    assert!(review.is_some());
    assert!(fields["interrupted"].is_null());
    assert_eq!(fields["proposed"], "fn fixed() {}\n");
    assert!(fields["unchanged"].is_null());
    assert!(next.rows.excerpts.is_empty());
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
    fs::write(root.join("a.rs"), "fn changed() {}\n").unwrap();
    let (mut stale, _, _) = iterative_task(&root, false);
    assert!(stale.resume(&staged, &mut details).is_err());
    assert!(matches!(staged.apply(&missing), Err(e) if e.contains("approval does not match")));
}

#[test]
fn rejected_action_never_submits_new_bytes_or_marks_a_task_complete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        LOOK,
        STAGE,
        r#"{"finish":"injected","lookup":["read",1,1]}"#,
        r#"{"finish":"second","finish":"duplicate"}"#,
        r#"{"edit":1,"version":1,"spans":[],"finish":"injected"}"#,
        r#"{"test":true,"finish":"injected"}"#,
    ]
    .into_iter();
    let (fields, review) = task
        .run(&prompt, &scope, |_, _, _| {
            Ok(replies.next().unwrap().into())
        })
        .unwrap();
    assert!(review.is_some());
    assert_eq!(fields["interrupted"], "yes");
    assert!(fields["explanation"].is_null());
    assert_eq!(fields["proposed"], "fn added() {");
    assert!(!fields.to_string().contains("injected"));
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}"
    );
}

#[test]
fn an_invalid_edit_keeps_draft_space_and_can_recover_from_a_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task
        .run(&prompt, &scope, |prompt, _, kind| {
            calls += 1;
            assert!(!prompt.contains("discarded text"));
            match calls {
                1 => Ok(LOOK.into()),
                2 => Ok(r#"{"edit":1,"spans":"discarded text"}"#.into()),
                3 => {
                    assert!(prompt.contains("Invalid edit format"));
                    assert_eq!(kind, Reply::Draft);
                    Err(Failure::OutputLimit)
                }
                4 => {
                    assert_eq!(kind, Reply::DraftAfterCutoff);
                    assert!(prompt.contains("Incomplete reply discarded"));
                    Ok(STAGE.into())
                }
                5 => {
                    assert_eq!(kind, Reply::Draft);
                    Ok(FINISH.into())
                }
                _ => panic!(),
            }
        })
        .unwrap();
    assert_eq!(calls, 5);
    assert_eq!(fields["proposed"], "fn added() {");
    assert!(fields["interrupted"].is_null());
}

#[test]
fn a_second_truncation_after_progress_can_recover_without_another_start() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task
        .run(&prompt, &scope, |prompt, _, kind| {
            calls += 1;
            match calls {
                1 => Ok(LOOK.into()),
                2 | 4 => {
                    assert_eq!(kind, Reply::Draft);
                    Err(Failure::OutputLimit)
                },
                3 => {
                    assert_eq!(kind, Reply::DraftAfterCutoff);
                    assert!(prompt.contains("Incomplete reply discarded"));
                    Ok(STAGE.into())
                }
                5 => {
                    assert_eq!(kind, Reply::DraftAfterCutoff);
                    assert!(prompt.contains("Incomplete reply discarded"));
                    assert!(prompt.contains("Read file 1 version 1"));
                    assert!(prompt.contains(r#"[1,"fn added() {"]"#));
                    Ok(r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn added() {}"]}],"summary":"Fixed the draft."}"#.into())
                }
                _ => panic!(),
            }
        })
        .unwrap();
    assert_eq!(calls, 5);
    assert!(fields["interrupted"].is_null());
    assert_eq!(fields["proposed"], "fn added() {}");
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}"
    );
    assert!(task.rows.excerpts.iter().all(|r| !r.text.contains("added")));
}

#[test]
fn a_lookup_bad_action_or_stale_edit_does_not_renew_output_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    for intervening in [None, Some(LOOK), Some("bad action"), Some(STAGE)] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut replies = [Some(LOOK), Some(STAGE), None]
            .into_iter()
            .chain(intervening.map(Some))
            .chain([None]);
        let (fields, _) = task
            .run(&prompt, &scope, |_, _, _| {
                replies
                    .next()
                    .unwrap()
                    .map(str::to_owned)
                    .ok_or(Failure::OutputLimit)
            })
            .unwrap();
        assert!(replies.next().is_none());
        assert_eq!(fields["interrupted"], "yes");
        assert_eq!(fields["proposed"], "fn added() {");
    }
}

// Exercise the actual worker and the UI's separate progress / command path.
// Always wake a waiting worker if an assertion in the simulated UI fails.
struct Controller(Steering);

impl Drop for Controller {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Controller {
    fn wait(&self) -> Value {
        let start = Instant::now();
        loop {
            let mut fields = json!({});
            self.0.progress(&mut fields);
            if fields["checkpoint"].is_string() {
                return fields;
            }
            assert!(start.elapsed() < Duration::from_secs(4));
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn task_progress_counts_in_flight_requests_retries_and_time_without_restarting_the_clock() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, true);
    let control = task.enable_steering(&scope).unwrap();
    task.retry_interrupted = true;
    let poll = || {
        let mut fields = json!({});
        control.progress(&mut fields);
        fields
    };
    assert!(poll()["turnsLeft"].is_null());
    let mut calls = 0;
    let mut previous = agent::WINDOW.as_secs();
    let _ = task.run(&prompt, &scope, |_, _, _| {
        calls += 1;
        let fields = poll();
        assert_eq!(fields["turnsLeft"], (agent::TURNS - calls).to_string());
        let seconds = fields["secondsLeft"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert!(seconds > 0 && seconds <= previous);
        previous = seconds;
        if calls == 1 {
            return Err(Failure::Interrupted("retry me".into()));
        }
        Ok(LOOK.into())
    });
    assert_eq!(calls, agent::TURNS);
    control.request(Instant::now(), 0);
    assert_eq!(poll()["secondsLeft"], "0");
    assert!(control.testing(Some((Instant::now(), "Swift"))));
    assert_eq!(poll()["checking"], "yes");
    control.stop();
    assert!(poll()["taskScope"].is_null());
}

#[test]
fn confirmed_searches_stream_separately_from_the_savable_log() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let control = task.enable_steering(&scope).unwrap();
    let mut calls = 0;
    let (out, _) = task
        .run(&prompt, &scope, |_, activity, _| {
            calls += 1;
            let mut progress = json!({});
            control.progress(&mut progress);
            assert!(!activity.contains("needle"));
            if calls == 3 {
                assert_eq!(progress["liveSearches"], r#"["needle",""]"#);
            } else {
                assert!(progress["liveSearches"].is_null());
            }
            Ok(match calls {
            1 => r#"{"lookups":[["find","rejected"],["read",0,1]]}"#,
            2 => r#"{"lookups":[["find","needle"],["read",1,1],["find","bad\u202e"]]}"#,
            3 => r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#,
            _ => FINISH,
        }.into())
        })
        .unwrap();
    assert!(!out["activity"].as_str().unwrap().contains("needle"));
    assert!(out["liveSearches"].is_null());
}

#[test]
fn live_diffs_only_follow_accepted_versions_and_disappear_on_undo() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn other() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, true);
    let control = task.enable_steering(&scope).unwrap();
    let poll = || {
        let mut fields = json!({});
        control.progress(&mut fields);
        assert_eq!(fields["taskScope"], scope);
        assert!(fields["checkpoint"].is_null());
        fields["liveDrafts"]
            .as_str()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
    };
    let mut actions = [
        r#"{"lookups":[["read",1,1],["read",2,1]]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn refused() {}"]}]}"#,
        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn updated() {}"]}]}"#,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn latest() {}"]}]}"#,
        r#"{"edit":1,"version":2,"spans":[{"first":1,"last":1,"lines":["fn old() {}"]}]}"#,
        r#"{"edit":2,"version":1,"spans":[{"first":1,"last":1,"lines":["fn other() {}"]}]}"#,
        r#"{"lookups":[["read",1,1]]}"#,
    ]
    .into_iter()
    .enumerate();
    let result = task.run(&prompt, &scope, |_, _, _| {
        let (step, action) = actions.next().unwrap();
        let rows = poll();
        match step {
            0 | 1 | 3 => assert!(rows.is_none()),
            2 => {
                let drafts = rows.unwrap();
                assert_eq!(drafts[0]["version"], 1);
                assert_eq!(drafts[0]["added"], 1);
                assert_eq!(drafts[0]["removed"], 1);
                assert!(drafts[0]["diff"].as_str().unwrap().contains("+fn new()"));
                assert!(drafts[0]["review"].is_null() && drafts[0]["proposed"].is_null());
            }
            4 => assert_eq!(rows.unwrap()[0]["path"], "b.rs"),
            5 => {
                let drafts = rows.unwrap();
                assert_eq!(drafts[0]["path"], "a.rs");
                assert_eq!(drafts[0]["version"], 2);
                assert!(!drafts.to_string().contains("refused"));
            }
            6 => assert_eq!(rows.unwrap().as_array().unwrap().len(), 1),
            7 => {
                assert_eq!(rows, Some(json!([])));
                return Err("finished polling".into());
            }
            _ => unreachable!(),
        }
        assert!(poll().is_none());
        Ok(action.into())
    });
    assert!(matches!(result, Err(message) if message == "finished polling"));
    assert!(actions.next().is_none());
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
}

#[test]
fn steering_survives_a_question_and_a_draft_without_changing_scope_or_refreshing_reads() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    assert!(task.enable_steering("another grant").is_none());
    let control = Controller(task.enable_steering(&scope).unwrap());
    let pause = json!({"scope": scope, "op": "pause_task"});
    assert!(control
        .0
        .command(&json!({"op":"pause_task", "scope":"stale"}))
        .is_err());
    let mut requests = Vec::new();
    let (fields, review) = std::thread::scope(|threads| {
        let ui = threads.spawn(move || {
            let question = control.wait();
            assert_eq!(question["questionPending"], "yes");
            let mut input = json!({"op":"resume_task","scope":scope,"checkpoint":question["checkpoint"],"guidance":""});
            assert!(control.0.command(&input).is_err());
            input["guidance"] = json!("x".repeat(1201));
            assert!(control.0.command(&input).is_err());
            input["guidance"] = json!("Use an alias");
            let accepted = control.0.command(&input).unwrap();
            assert_eq!(accepted["acceptedGuidance"], "\nEngineer guidance · Use an alias\n");
            let pending = control.wait();
            assert!(pending["decision"].as_str().unwrap().contains("+fn added()"));
            assert!(control.0.command(&input).is_err());
            input["checkpoint"] = pending["checkpoint"].clone();
            input["guidance"] = json!("Keep the name");
            control.0.command(&input).unwrap();
            control
        });
        let mut replies = [LOOK, r#"{"blocked":"Which name?"}"#, STAGE, STAGE, FINISH].into_iter();
        let gate = task.steering.clone().unwrap();
        let result = task.run(&prompt, pause["scope"].as_str().unwrap(), |text, _, _| {
            requests.push(text.to_owned());
            if requests.len() == 3 {
                gate.command(&pause).unwrap();
            }
            Ok(replies.next().unwrap().into())
        });
        gate.stop();
        ui.join().unwrap();
        result.unwrap()
    });
    assert!(!requests[1].contains("Use an alias"));
    assert!(requests[2].contains("Which name?") && requests[2].contains("Use an alias"));
    assert!(requests[3].contains("Keep the name"));
    assert!(requests[4].contains("Edit rejected"));
    assert!(fields["instruction"]
        .as_str()
        .unwrap()
        .contains("Use an alias"));
    assert!(fields["instruction"]
        .as_str()
        .unwrap()
        .contains("Keep the name"));
    assert!(review.is_some());
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
}

#[test]
fn stopping_or_ending_a_paused_draft_does_not_send_or_write_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    for stop in [true, false] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let gate = task.enable_steering(&scope).unwrap();
        let control = Controller(gate.clone());
        let result = std::thread::scope(|threads| {
            let ui = threads.spawn(move || {
                let pending = control.wait();
                if !stop {
                    control.0.command(&json!({"op":"review_task","scope":pending["taskScope"],"checkpoint":pending["checkpoint"]})).unwrap();
                }
            });
            let mut replies = [LOOK, STAGE].into_iter();
            let result = task.run(&prompt, &scope, |_, _, _| {
                let next = replies.next().unwrap();
                if next == STAGE {
                    gate.command(&json!({"op":"pause_task","scope":scope}))
                        .unwrap();
                }
                Ok(next.into())
            });
            ui.join().unwrap();
            result
        });
        if stop {
            assert!(result.is_err());
        } else {
            let (fields, review) = result.unwrap();
            assert!(review.unwrap().interrupted);
            assert_eq!(fields["proposed"], "fn added() {\n");
        }
        assert_eq!(
            fs::read_to_string(root.join("a.rs")).unwrap(),
            "fn old() {}\n"
        );
    }
}

#[test]
fn restricted_reads_grant_only_the_lines_actually_shown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("a.rs"),
        "fn first() {}\nfn old() {}\nfn last() {}\n",
    )
    .unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let read = r#"{"lookup":["read",1,2,2]}"#;
    let mut responses = [
        read.to_owned(),
        STAGE.replace(r#""first":1,"last":1"#, r#""first":3,"last":3"#),
        STAGE
            .replace(r#""first":1,"last":1"#, r#""first":2,"last":2"#)
            .replace("fn added() {", "fn added() {}"),
        r#"{"edit":1,"version":1,"spans":[{"first":3,"last":3,"lines":["fn not_read() {}"]}]}"#
            .into(),
        FINISH.into(),
    ]
    .into_iter()
    .enumerate();
    let (fields, _) = task
        .run(&prompt, &scope, |text, _, kind| {
            let (index, next) = responses.next().unwrap();
            match index {
                0 => assert_eq!(kind, Reply::Json),
                1 => {
                    assert_eq!(kind, Reply::Draft);
                    assert!(text.contains("lines 2–2") && text.contains("fn old()"));
                    assert!(!text.contains("fn first()") && !text.contains("fn last()"));
                }
                2 | 4 => assert!(text.contains("Edit rejected")),
                3 => {
                    assert_eq!(kind, Reply::Draft);
                    assert!(text.contains("Read file 1 version 1, lines 2–2"));
                    assert!(text.contains(r#"[2,"fn added() {}"]"#));
                }
                _ => unreachable!(),
            }
            Ok(next)
        })
        .unwrap();
    assert_eq!(
        fields["proposed"],
        "fn first() {}\nfn added() {}\nfn last() {}\n"
    );
    for end in [json!(0), json!(1), json!("2"), json!(null), json!(true)] {
        let mut evidence = Evidence::default();
        assert!(Snapshot::lookup(
            &task.snapshot.files,
            &[json!("read"), json!(1), json!(2), end],
            &mut evidence
        )
        .is_err());
        assert!(evidence.excerpts.is_empty());
    }
}

#[test]
fn a_python_task_can_propose_a_helper_but_only_apply_writes_it() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir(root.join("service")).unwrap();
    fs::write(root.join("service/app.py"), "price = 10\n").unwrap();
    let mut snapshot = Snapshot::read(&root, "service", "py", None).unwrap();
    snapshot.purpose = Purpose::Task;
    snapshot.allow_related = true;
    snapshot.draft_set = true;
    let goal = "Add a helper for the existing price";
    let mut details = snapshot.preview_mode(goal, "", true).unwrap();
    let mut task = Pending::new(
        snapshot,
        Evidence::default(),
        &mut details,
        root.clone(),
        goal,
        "",
        String::new(),
    );
    task.offer_source_name(&mut details);
    assert_eq!(details["creationTypes"], "py");
    let preview = details["prompt"].as_str().unwrap();
    assert!(!preview.contains("Cargo") && !preview.contains("Swift"));
    let scope = details["draftScope"].as_str().unwrap();
    let mut prompt = details["prompt"].as_str().unwrap().to_owned();
    task.approve_source_name(scope, &mut prompt).unwrap();
    let mut replies = [
        LOOK,
        r#"{"create":"wrong","destination":{"beside":1,"name":"price.ts"}}"#,
        r#"{"create":"price = 10","destination":{"beside":1,"name":"prices.py"}}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["from .prices import price"]}]}"#,
        FINISH,
    ].into_iter();
    let (mut fields, review) = task
        .run(&prompt, scope, |_, _, _| Ok(replies.next().unwrap().into()))
        .unwrap();
    let review = review.unwrap();
    assert_eq!(fields["newSource"], "service/prices.py");
    assert!(!root.join("service/prices.py").exists());
    assert_eq!(
        fs::read_to_string(root.join("service/app.py")).unwrap(),
        "price = 10\n"
    );
    fields["approveAll"] = json!("yes");
    review.apply(&fields).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("service/prices.py")).unwrap(),
        "price = 10\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("service/app.py")).unwrap(),
        "from .prices import price\n"
    );
    assert!(!root.join("service/price.ts").exists());
}

#[test]
fn a_task_can_name_one_sibling_only_after_current_explicit_approval() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn old() {}\n").unwrap();
    let start = || {
        let mut snapshot = Snapshot::read(&root, "src", "rs", None).unwrap();
        snapshot.purpose = Purpose::Task;
        snapshot.allow_related = true;
        snapshot.draft_set = true;
        let mut details = snapshot.preview_mode("extract a module", "", true).unwrap();
        let mut task = Pending::new(
            snapshot,
            Evidence::default(),
            &mut details,
            root.clone(),
            "extract a module",
            "",
            String::new(),
        );
        task.offer_source_name(&mut details);
        assert_eq!(details["creationScope"], details["draftScope"]);
        assert!(details["creationRule"].as_str().unwrap().contains("beside"));
        let prompt = details["prompt"].as_str().unwrap().to_owned();
        let grant = details["draftScope"].as_str().unwrap().to_owned();
        (task, prompt, grant)
    };
    let create = r#"{"create":"pub fn first() {}","destination":{"beside":1,"name":"helper.rs"}}"#;
    let (mut task, prompt, scope) = start();
    assert!(task
        .run(&prompt, &scope, |_, _, _| Ok(create.into()))
        .is_err());
    // A file that disappeared after the preview cannot be recreated
    // with a second file number, even with a different case.
    let (mut stale, mut prompt, scope) = start();
    stale.approve_source_name(&scope, &mut prompt).unwrap();
    fs::rename(root.join("src/lib.rs"), root.join("held")).unwrap();
    let mut first = true;
    let rejected = stale.run(&prompt, &scope, |sent, _, _| {
        if !std::mem::take(&mut first) {
            assert!(sent.contains("New file unavailable"));
            return Err("done".into());
        }
        Ok(r#"{"create":"bad","destination":{"beside":1,"name":"Lib.rs"}}"#.into())
    });
    assert!(rejected.is_err());
    fs::rename(root.join("held"), root.join("src/lib.rs")).unwrap();
    let (mut changed, mut prompt, scope) = start();
    let narrowed = changed
        .restrict_draft(&mut prompt, &scope, "[1]", false)
        .unwrap();
    assert!(changed.approve_source_name(&scope, &mut prompt).is_err());
    assert!(changed
        .approve_source_name(narrowed["draftScope"].as_str().unwrap(), &mut prompt)
        .is_err());
    for collide in [true, false] {
        let (mut task, mut prompt, scope) = start();
        task.approve_source_name(&scope, &mut prompt).unwrap();
        assert!(prompt.contains("beside"));
        let mut replies = [
            LOOK,
            r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["pub mod helper;"]}]}"#,
            r#"{"create":"   ","destination":{"beside":1,"name":"helper.rs"}}"#,
            r#"{"create":"bad","destination":{"beside":1,"name":"../escape.rs"}}"#,
            r#"{"create":"bad","destination":{"beside":1,"name":"lib.rs"}}"#,
            r#"{"create":"bad","destination":{"beside":2,"name":"other.rs"}}"#,
            create,
            r#"{"create":"bad","destination":{"beside":1,"name":"extra.rs"}}"#,
            r#"{"lookup":["read",2,1]}"#,
            r#"{"edit":2,"version":1,"spans":[{"first":1,"last":1,"lines":["pub fn second() {}"]}]}"#,
            FINISH,
        ].into_iter();
        let (mut fields, review) = task
            .run(&prompt, &scope, |sent, _, _| {
                assert!(!sent.contains("../escape.rs"));
                Ok(replies.next().unwrap().into())
            })
            .unwrap();
        let review = review.unwrap();
        assert_eq!(fields["newSource"], "src/helper.rs");
        assert_eq!(fields["proposed"], "pub fn second() {}\n");
        assert_eq!(review.proposed_hashes().len(), 2);
        assert_eq!(task.retry_task().unwrap().1.paths, ["src/lib.rs"]);
        assert!(!root.join("src/helper.rs").exists());
        let (mut retry, initial, _) = start();
        let mut details = json!({"prompt":initial});
        assert!(retry.resume(&review, &mut details).is_err());
        retry.reserve_source("src/helper.rs", &mut details).unwrap();
        retry.resume(&review, &mut details).unwrap();
        fields["approveAll"] = json!("yes");
        if collide {
            fs::write(root.join("src/helper.rs"), "other work").unwrap();
            assert!(review.apply(&fields).is_err());
            assert_eq!(
                fs::read_to_string(root.join("src/helper.rs")).unwrap(),
                "other work"
            );
            assert_eq!(
                fs::read_to_string(root.join("src/lib.rs")).unwrap(),
                "pub fn old() {}\n"
            );
            fs::rename(root.join("src/helper.rs"), root.join("preserved")).unwrap();
        } else {
            let (_, receipt) = review.apply(&fields).unwrap();
            receipt.verify(&root).unwrap();
            assert_eq!(
                fs::read_to_string(root.join("src/helper.rs")).unwrap(),
                "pub fn second() {}\n"
            );
            assert_eq!(
                fs::read_to_string(root.join("src/lib.rs")).unwrap(),
                "pub mod helper;\n"
            );
        }
    }
}

#[test]
fn an_iterative_task_can_only_create_at_the_reserved_path_and_revise_by_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    let name = "tests/new.rs";
    let create = r#"{"create":"fn extra() {}"}"#;
    let (mut task, prompt, scope) = iterative_task(&root, false);
    assert!(task
        .run(&prompt, &scope, |_, _, _| Ok(create.into()))
        .is_err());
    let (mut task, prompt, scope) = iterative_task(&root, true);
    let mut details = json!({"prompt":prompt});
    task.reserve_source(name, &mut details).unwrap();
    let prompt = details["prompt"].as_str().unwrap();
    assert!(prompt.contains(name));
    let mut answers = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#,
        create,
        r#"{"lookup":["read",2,1,1]}"#,
        r##"{"edit":2,"version":1,"spans":[{"first":1,"last":1,"lines":["#[test] fn extra() {}"]}]}"##,
        FINISH,
    ]
    .into_iter();
    let (mut fields, review) = task
        .run(prompt, &scope, |_, _, _| Ok(answers.next().unwrap().into()))
        .unwrap();
    let review = review.unwrap();
    assert_eq!(fields["newSource"], name);
    assert!(task.rows.excerpts.iter().all(|e| e.file == 1));
    assert_eq!(fields["proposed"], "#[test] fn extra() {}\n");
    assert!(!root.join(name).exists());
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
    let (mut retry, prompt, _) = iterative_task(&root, true);
    let mut details = json!({"prompt":prompt});
    assert!(retry.resume(&review, &mut details).is_err());
    retry.reserve_source(name, &mut details).unwrap();
    retry.resume(&review, &mut details).unwrap();
    assert!(details["prompt"]
        .as_str()
        .unwrap()
        .contains("#[test] fn extra()"));
    fields["approveAll"] = json!("yes");
    let (_, receipt) = review.apply(&fields).unwrap();
    receipt.verify(&root).unwrap();
    assert_eq!(
        fs::read_to_string(root.join(name)).unwrap(),
        "#[test] fn extra() {}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn new() {}\n"
    );
}

#[test]
fn an_explicit_read_can_use_the_group_budget_without_losing_its_tail_on_overlap() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let text = (1..=400)
        .map(|n| format!("// line {n} {}\n", "x".repeat(78)))
        .collect::<String>();
    fs::write(root.join("a.rs"), &text).unwrap();
    for group in [
        r#"{"lookup":["read",1,20,400]}"#,
        r#"{"lookups":[["read",1,20,400],["read",1,1,2]]}"#,
        r#"{"lookups":[["find","absent"],["read",1,20,400]]}"#,
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut script = [
            group,
            r#"{"lookup":["read",1,16,25]}"#,
            r#"{"edit":1,"version":0,"spans":[{"first":350,"last":350,"lines":["// unseen"]}]}"#,
            r#"{"edit":1,"version":0,"spans":[{"first":200,"last":200,"lines":["// accepted"]}],"finish":"Done"}"#,
        ].into_iter().enumerate();
        let (fields, _) = task
            .run(&prompt, &scope, |sent, _, _| {
                let (step, action) = script.next().unwrap();
                assert!(sent.len() <= TASK_BYTES);
                if step > 0 {
                    assert!(sent.contains("// line 200 ") && !sent.contains("// line 350 "));
                    assert_eq!(sent.matches("// line 20 ").count(), 1);
                    assert!(!sent.contains("// unseen"));
                }
                if step == 3 {
                    assert!(sent.contains("Edit rejected"));
                }
                Ok(action.into())
            })
            .unwrap();
        let proposed = fields["proposed"].as_str().unwrap();
        assert_eq!(proposed.lines().nth(199), Some("// accepted"));
        assert_eq!(proposed.lines().nth(349), text.lines().nth(349));
    }
}

#[test]
fn grouped_reads_reuse_unused_space_without_authorizing_discarded_rows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let text = (1..=90)
        .map(|n| format!("// {n:02} {}\n", "x".repeat(72)))
        .collect::<String>();
    fs::write(root.join("a.rs"), text).unwrap();
    for group in [
        r#"{"lookups":[["read",1,1],["find","absent"],["find","missing"],["find","no hit"]]}"#,
        r#"{"lookups":[["find","absent"],["find","missing"],["find","no hit"],["read",1,1]]}"#,
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut script = [
            group,
            r#"{"edit":1,"version":0,"spans":[{"first":70,"last":70,"lines":["// unseen"]}]}"#,
            r#"{"edit":1,"version":0,"spans":[{"first":55,"last":55,"lines":["// accepted"]}],"summary":"Done"}"#,
        ].into_iter().enumerate();
        let (fields, _) = task
            .run(&prompt, &scope, |sent, _, _| {
                let (step, action) = script.next().unwrap();
                if step > 0 {
                    assert!(sent.contains("// 55 ") && !sent.contains("// 70 "));
                    assert!(!sent.contains("// unseen"));
                }
                if step == 2 {
                    assert!(sent.contains("Edit rejected"));
                }
                Ok(action.into())
            })
            .unwrap();
        assert!(fields["proposed"].as_str().unwrap().contains("// accepted"));
        assert!(fields["proposed"].as_str().unwrap().contains("// 70 "));
    }
}

#[test]
fn disjoint_spans_can_arrive_in_either_order_but_search_cannot_fill_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn a() {}\nfn hidden() {}\nfn a() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn b() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, true);
    let mut replies = [
        r#"{"lookups":[["read",1,1,1],["find","hidden"],["read",1,3],["read",2,1]]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":2,"lines":["fn lost() {}"]}]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":3,"last":3,"lines":["fn right() {}"]},{"first":1,"last":1,"lines":["fn left() {}"]}]}"#,
        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn b() { left() }"]}]}"#,
        FINISH,
    ].into_iter().enumerate();
    let (fields, review) = task
        .run(&prompt, &scope, |sent, progress, _| {
            let (i, reply) = replies.next().unwrap();
            assert!(!sent.contains("fn lost"));
            if i == 1 {
                assert_eq!(progress.lines().count(), 4);
                assert!(progress.contains("\nSearch · a.rs · 1 line\nRead a.rs"));
                assert!(!progress.contains("hidden"));
                assert!(sent.contains(r#"[3,"fn a() {}"]"#));
                assert!(sent.contains("Read file 2 version 0"));
            }
            if i == 2 {
                assert!(sent.contains("Edit rejected"));
            }
            if i == 3 {
                assert!(progress.contains("Staged a.rs · version 1 · +2 −2"));
                assert!(!sent.contains("Read file 1 version 0"));
            }
            Ok(reply.into())
        })
        .unwrap();
    assert!(review.is_some());
    assert_eq!(fields["added"], "2");
    assert_eq!(fields["removed"], "2");
    assert_eq!(
        fields["proposed"],
        "fn left() {}\nfn hidden() {}\nfn right() {}\n"
    );
    assert_eq!(task.rows.completed, 4);
}

#[test]
fn reordered_task_ranges_still_reject_an_overlap_as_a_whole() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut actions = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":3,"last":3,"lines":[]},{"first":1,"last":3,"lines":["fn lost() {}"]}]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":2,"last":2,"lines":["fn kept() {}"]}],"summary":"Updated"}"#,
    ].into_iter();
    let (fields, _) = task
        .run(&prompt, &scope, |_, _, _| {
            Ok(actions.next().unwrap().into())
        })
        .unwrap();
    assert!(fields["activity"]
        .as_str()
        .unwrap()
        .contains("non-overlapping"));
    assert_eq!(fields["proposed"], "fn a() {}\nfn kept() {}\nfn c() {}\n");
}

#[test]
fn finish_on_an_edit_only_submits_that_edit_after_validation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut actions = [
        LOOK,
        STAGE,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn wrong() {}"]}],"finish":"Do not submit","summary":"Also wrong"}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn stale() {}"]}],"finish":"Not ready"}"#,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn fixed() {}"]}],"finish":"Ready to review","check":"project"}"#,
    ].into_iter();
    let (fields, _) = task
        .run(&prompt, &scope, |sent, _, _| {
            assert!(!sent.contains("fn wrong") && !sent.contains("fn stale"));
            Ok(actions.next().unwrap().into())
        })
        .unwrap();
    assert!(actions.next().is_none());
    assert_eq!(fields["proposed"], "fn fixed() {}\n");
    assert_eq!(fields["explanation"], "Ready to review");
    assert_eq!(fields["requestedCheck"], "project");
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
}

#[test]
fn rejected_action_is_never_replayed_and_only_fresh_input_can_finish() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    for bad in [
        json!({"finish":"secret".repeat(210)}).to_string(),
        json!({"edit":1,"version":1,"spans":[],"summary":"secret".repeat(210)}).to_string(),
        r#"{"edit":1,"version":1,"spans":[],"summary":"secret","summary":"duplicate"}"#.into(),
        r#"{"edit":1,"version":1,"spans":[],"finish":"secret"}"#.into(),
        r#"{"finish":"secret","command":"run"}"#.into(),
        r#"{"edit":1,"version":1,"spans":[{"first":1,"first":2,"last":1,"lines":["secret"]}]}"#
            .into(),
        r#"[["secret"]]"#.into(),
        r#"{"lookup":["find",1,"secret"]}"#.into(),
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut replies = [LOOK, STAGE, bad.as_str(), FINISH].into_iter().enumerate();
        let (fields, review) = task
            .run(&prompt, &scope, |sent, _, _| {
                let (i, reply) = replies.next().unwrap();
                assert!(!sent.contains("secret"));
                if i == 3 {
                    assert!(sent.contains("Invalid action discarded"));
                }
                Ok(reply.into())
            })
            .unwrap();
        assert!(review.is_some());
        assert_eq!(fields["proposed"], "fn added() {");
        assert_eq!(
            fields["explanation"],
            "Change both APIs. Check the project."
        );
        assert!(fields["interrupted"].is_null());
        assert!(replies.next().is_none());
    }
}

#[test]
fn isolated_malformed_actions_can_recover_without_replaying_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    let bad = r#"{"lookups":[["search","hidden"]]}"#;
    for stopped in [false, true] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let last = if stopped { bad } else { FINISH };
        let mut replies = [bad, LOOK, bad, STAGE, bad, LOOK, bad, bad, bad, last].into_iter();
        let (fields, review) = task
            .run(&prompt, &scope, |sent, _, _| {
                assert!(!sent.contains("hidden"));
                Ok(replies.next().unwrap().into())
            })
            .unwrap();
        assert!(replies.next().is_none() && review.is_some());
        assert_eq!(fields["interrupted"] == "yes", stopped);
        assert_eq!(fields["proposed"], "fn added() {");
        assert_eq!(
            fs::read_to_string(root.join("a.rs")).unwrap(),
            "fn old() {}"
        );
    }
}

#[test]
fn a_cutoff_during_recovery_neither_resets_nor_uses_a_format_retry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    for stopped in [false, true] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut calls = 0;
        let (fields, _) = task
            .run(&prompt, &scope, |sent, _, _| {
                calls += 1;
                assert!(!sent.contains("hidden"));
                match calls {
                    1 => Ok(LOOK.into()),
                    2 => Ok(STAGE.into()),
                    3 | 5 | 6 => Ok("hidden".into()),
                    4 => Err(Failure::OutputLimit),
                    7 if stopped => Ok("hidden".into()),
                    7 => Ok(FINISH.into()),
                    _ => panic!("extra recovery"),
                }
            })
            .unwrap();
        assert_eq!(calls, 7);
        assert_eq!(fields["interrupted"] == "yes", stopped);
        assert_eq!(fields["proposed"], "fn added() {");
    }
}

#[test]
fn malformed_lookup_discards_the_whole_group_and_stops_on_persistent_errors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn undisclosed() {}").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let malformed = r#"{"lookups":[["read",1,1],["search","private term"]]}"#;
    let mut calls = 0;
    let result = task.run(&prompt, &scope, |sent, activity, _| {
        calls += 1;
        assert!(!sent.contains("private term") && !sent.contains("fn undisclosed()"));
        if calls == 1 {
            return Ok(malformed.into());
        }
        assert!(sent.contains("Invalid action discarded") && sent.contains("Lookup forms"));
        assert!(activity.contains("Invalid action discarded"));
        assert!(!activity.contains("Lookup forms") && !activity.contains("private term"));
        Ok(malformed.into())
    });
    assert!(result.is_err());
    assert_eq!(calls, agent::ACTION_REPAIRS + 1);
    assert!(task.rows.excerpts.is_empty());
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn undisclosed() {}"
    );
}

#[test]
fn invalid_lookup_groups_yield_no_reusable_evidence_or_authority() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}").unwrap();
    for bad in [
        r#"{"lookups":[]}"#,
        r#"{"lookups":[["read",1,1],["read",2,1]]}"#,
        r#"{"lookups":[["read",1,1],["read",1,1],["read",1,1],["read",1,1],["read",1,1]]}"#,
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut calls = 0;
        assert!(task
            .run(&prompt, &scope, |_, _, _| {
                calls += 1;
                Ok(bad.into())
            })
            .is_err());
        assert_eq!(calls, agent::ACTION_REPAIRS + 1);
        assert!(task.rows.excerpts.is_empty());
    }
}

#[test]
fn a_bad_file_number_or_malformed_reply_does_not_erase_valid_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // Keep the probe outside the normal context of the staged diff.
    fs::write(root.join("a.rs"), "fn old() {}\n\n\n\n\n\n// unseen\n").unwrap();
    for (bad, hint) in [
        ("some prose", "Expected one JSON object"),
        (r#"{"edit":1,"finish":"private"}"#, "Invalid edit format"),
        (r#"{"edit":1,"test":true}"#, "Conflicting actions"),
        (r#"{"test":true}"#, "Invalid or unavailable check"),
        (r#"{"lookup":["read",3,1]}"#, "Invalid lookup"),
        (
            r#"{"lookups":[["read",1,7],["find","private",2]]}"#,
            "Invalid lookup",
        ),
        (
            r#"{"edit":0,"version":0,"spans":[]}"#,
            "Invalid edit format",
        ),
        (r#"{"create":"private"}"#, "Invalid or unavailable creation"),
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut script = [r#"{"lookup":["read",1,1,1]}"#, STAGE, bad, LOOK, FINISH]
            .into_iter()
            .enumerate();
        let (fields, review) = task
            .run(&prompt, &scope, |sent, _, kind| {
                let (step, action) = script.next().unwrap();
                if step == 3 {
                    assert_eq!(kind, Reply::Draft);
                    assert!(sent.contains("Invalid action discarded"));
                    assert!(sent.contains(hint));
                    assert!(
                        !sent.contains("some prose")
                            && !sent.contains("private")
                            && !sent.contains("unseen")
                    );
                }
                if step == 4 {
                    assert_eq!(kind, Reply::Draft);
                }
                Ok(action.into())
            })
            .unwrap();
        assert!(review.is_some() && fields["interrupted"].is_null());
        assert!(fields["proposed"]
            .as_str()
            .unwrap()
            .starts_with("fn added()"));
        assert!(!root.join("private").exists());
    }
}

#[test]
fn invalid_replacement_content_keeps_the_last_version_available_for_repair() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    for (lines, reason) in [
        (vec!["discarded\n}".to_owned()], "one string per line"),
        (vec!["discarded".repeat(2000)], "16,000"),
        (vec![], "empty the file"),
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let invalid = json!({"edit":1,"version":1,"summary":"discarded",
            "spans":[{"first":1,"last":1,"lines":lines}]})
        .to_string();
        let mut script = [LOOK, STAGE, &invalid].into_iter();
        let (fields, review) = task.run(&prompt, &scope, |sent, _, _| {
            if let Some(reply) = script.next() {
                return Ok(reply.into());
            }
            assert!(sent.contains(reason) && sent.contains("Read file 1 version 1"));
            assert!(sent.contains("fn added()") && !sent.contains("discarded"));
            Ok(r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn fixed() {}"]}],"summary":"Repaired"}"#.into())
        }).unwrap();
        assert!(review.is_some());
        assert_eq!(fields["proposed"], "fn fixed() {}\n");
        assert_eq!(fields["explanation"], "Repaired");
        assert_eq!(
            fs::read_to_string(root.join("a.rs")).unwrap(),
            "fn old() {}\n"
        );
    }
}

#[test]
fn final_edit_can_submit_only_its_own_validated_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn added() {"]}],"summary":"premature"}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn wrong() {}"]}],"summary":"stale"}"#,
        LOOK,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn added() {}"]}],"summary":"Renamed. Check callers."}"#,
    ].into_iter().enumerate();
    let (fields, review) = task
        .run(&prompt, &scope, |sent, _, _| {
            let (i, reply) = replies.next().unwrap();
            if i == 2 {
                assert!(sent.contains("parser diagnostics"));
            }
            if i == 3 {
                assert!(sent.contains("Edit rejected"));
            }
            assert!(!sent.contains("premature") && !sent.contains("stale"));
            Ok(reply.into())
        })
        .unwrap();
    assert!(replies.next().is_none() && review.is_some());
    assert_eq!(fields["explanation"], "Renamed. Check callers.");
    assert_eq!(fields["proposed"], "fn added() {}\n");
    assert!(fields["interruption"].is_null());
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
}

#[test]
fn reminders_are_bounded_to_three_accepted_notes_in_the_current_task() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    for _ in 0..2 {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let mut step = 0;
        let (fields, _) = task
            .run(&prompt, &scope, |sent, _, _| {
                step += 1;
                assert!(!sent.contains("discarded note"));
                if step == 1 {
                    assert!(!sent.contains("Earlier model note"));
                }
                match step {
                    1..=4 => Ok(
                        json!({"lookup":["read",1,1],"note":format!("finding {step}")}).to_string(),
                    ),
                    5 => Ok(r#"{"edit":1,"version":3,"spans":[],"note":"discarded note"}"#.into()),
                    6 => {
                        assert!(!sent.contains("finding 1"));
                        assert!(
                            sent.contains("finding 2")
                                && sent.contains("finding 3")
                                && sent.contains("finding 4")
                        );
                        Ok(r#"{"blocked":"Needs input."}"#.into())
                    }
                    _ => panic!("unexpected action"),
                }
            })
            .unwrap();
        assert!(fields["activity"].as_str().unwrap().contains("finding 1"));
    }
}

#[test]
fn one_file_can_be_enough_after_reviewing_the_whole_task() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn other() {}\n").unwrap();
    for complete in [true, false] {
        let (mut task, prompt, scope) = iterative_task(&root, true);
        let mut step = 0;
        let (fields, _) = task.run(&prompt, &scope, |sent, live, _| {
            step += 1;
            assert_eq!(sent.contains("Found the old name"), step > 1);
            assert_eq!(sent.contains("Renamed one function"), step > 2);
            assert!(!sent.contains("unauthorized.rs"));
            let reply = match step {
                1 => r#"{"lookup":["read",1,1],"note":"Found the old name"}"#,
                2 => {
                    assert!(live.contains("Qwen · Found the old name"));
                    r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn better() {}"]}],"note":"Renamed one function","summary":"First part","check":"library"}"#
                }
                3 => {
                    assert!(live.contains("Qwen · Renamed one function"));
                    assert!(live.contains("Staged a.rs · version 1") && !live.contains("Found the old name"));
                    assert!(!live.contains("Investigate and complete"));
                    assert!(sent.contains("Checking the draft against the full task"));
                    assert!(sent.contains("fn better()"));
                    assert!(!sent.contains("First part"));
                    if complete {
                        r#"{"finish":"The caller already handles this."}"#
                    } else {
                        r#"{"lookup":["read",2,1],"note":"first\nStaged unauthorized.rs"}"#
                    }
                }
                4 => r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn caller() { better() }"]}],"summary":"Both parts","check":"project"}"#,
                _ => panic!("unexpected additional check"),
            };
            Ok(reply.into())
        }).unwrap();
        assert_eq!(fields["companions"].is_string(), !complete);
        let log = fields["activity"].as_str().unwrap();
        assert_eq!(log.matches("Staged a.rs · version 1").count(), 1);
        assert!(!log.contains("unauthorized.rs"));
        if complete {
            assert_eq!(fields["explanation"], "The caller already handles this.");
            assert!(fields["requestedCheck"].is_null());
        } else {
            assert_eq!(fields["explanation"], "Both parts");
            assert_eq!(fields["requestedCheck"], "project");
        }
    }
}

#[test]
fn reserved_file_submission_respects_diagnostics_in_the_other_draft() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    for broken in [false, true] {
        let (mut task, prompt, scope) = iterative_task(&root, true);
        let mut details = json!({"prompt":prompt});
        task.reserve_source("tests/new.rs", &mut details).unwrap();
        let mut actions = vec![LOOK];
        if broken {
            actions.push(STAGE);
        }
        actions.push(r#"{"create":"fn extra() {}","summary":"New test."}"#);
        if broken {
            actions.push(FINISH);
        } else {
            actions.push(r#"{"finish":"New test."}"#);
        }
        let mut actions = actions.into_iter();
        let (fields, _) = task
            .run(details["prompt"].as_str().unwrap(), &scope, |_, _, _| {
                Ok(actions.next().unwrap().into())
            })
            .unwrap();
        assert!(actions.next().is_none());
        assert_eq!(
            fields["explanation"],
            if broken {
                "Change both APIs. Check the project."
            } else {
                "New test."
            }
        );
        assert!(!root.join("tests/new.rs").exists());
    }
}

#[test]
fn narrowed_task_can_read_both_files_but_only_draft_in_the_grant() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn context() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn target() {}\n").unwrap();
    let (mut task, mut prompt, scope) = iterative_task(&root, true);
    let before = prompt.clone();
    for invalid in ["[0]", "[1,1]", "[3]", "[]", "[2,1]", "[\"a.rs\"]"] {
        assert!(task
            .restrict_draft(&mut prompt, &scope, invalid, false)
            .is_err());
        assert_eq!(prompt, before);
        assert!(task.accepts(&scope));
    }
    let first = task
        .restrict_draft(&mut prompt, &scope, "[1]", false)
        .unwrap();
    let old = first["draftScope"].as_str().unwrap();
    let both = task
        .restrict_draft(&mut prompt, old, "[1,2]", true)
        .unwrap();
    assert_eq!(both["targetNumbers"], "[1,2]");
    assert_eq!(both["targetNames"], "a.rs\nb.rs");
    assert!(!task.accepts(old));
    let second = both["draftScope"].as_str().unwrap();
    for (stale, targets) in [(old, "[1]"), (second, "[3]"), (second, "[]")] {
        assert!(task
            .restrict_draft(&mut prompt, stale, targets, true)
            .is_err());
        assert_eq!(prompt, both["prompt"]);
        assert!(task.accepts(second));
    }
    let details = task
        .restrict_draft(&mut prompt, second, "[2]", true)
        .unwrap();
    assert!(!task.accepts(second));
    assert_eq!(details["targetNames"], "b.rs");
    assert_eq!(details["targetNumbers"], "[2]");
    assert_eq!(task.retry_task().unwrap().1.targets, Some(vec![2]));
    assert!(prompt.starts_with(&before));
    assert_eq!(prompt.matches("Edit permission:").count(), 1);
    assert!(!task.accepts(&scope));
    let narrowed = details["draftScope"].as_str().unwrap();
    assert!(task
        .restrict_draft(&mut prompt, narrowed, "[1,2]", false)
        .is_err());
    let mut replies = [
        r#"{"lookups":[["read",1,1],["read",2,1]]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn forbidden() {}"]}],"summary":"no"}"#,
        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn allowed() {}"]}],"summary":"ok"}"#,
    ].into_iter().enumerate();
    let (result, review) = task
        .run(&prompt, narrowed, |sent, _, _| {
            let (i, reply) = replies.next().unwrap();
            assert!(sent.contains("ONLY file numbers [2]") && !sent.contains("forbidden"));
            assert!(!sent.contains("edit 1, version"));
            assert_eq!(i > 0, sent.contains("edit 2, version 0, ranges [[1,1]]"));
            if i == 2 {
                assert!(sent.contains("fn context()") && sent.contains("read-only context"));
            }
            Ok(reply.into())
        })
        .unwrap();
    assert!(result["companions"].is_null());
    assert_eq!(result["proposed"], "fn allowed() {}\n");
    let (mut fresh, prompt, fresh_scope) = iterative_task(&root, true);
    let mut details = json!({"prompt":prompt});
    fresh.resume(&review.unwrap(), &mut details).unwrap();
    let mut resumed = details["prompt"].as_str().unwrap().to_owned();
    assert!(fresh
        .restrict_draft(&mut resumed, &fresh_scope, "[1]", false)
        .is_err());
    let limited = fresh
        .restrict_draft(&mut resumed, &fresh_scope, "[2]", false)
        .unwrap();
    assert!(limited["targetNumbers"].is_null());
    assert!(fresh
        .restrict_draft(
            &mut resumed,
            limited["draftScope"].as_str().unwrap(),
            "[1,2]",
            true
        )
        .is_err());
    assert!(fresh.initial.unwrap().contains("ONLY file numbers [2]"));
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn context() {}\n"
    );
}

#[test]
fn maintenance_discovery_can_cite_a_problem_but_has_no_edit_grant() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn first() {}\n").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    snapshot.purpose = Purpose::Discovery;
    assert!(snapshot.preview_mode("Investigate", "", true).is_err());
    let mut details = snapshot.preview("Investigate", "").unwrap();
    let mut pending = Pending::new(
        snapshot,
        Evidence::default(),
        &mut details,
        root.clone(),
        "Investigate",
        "",
        String::new(),
    );
    assert!(details["draftScope"].is_null() && pending.retry_task().is_none());
    let scope = details["scope"].as_str().unwrap();
    let prompt = details["prompt"].as_str().unwrap();
    assert!(!pending.accepts_draft(scope));
    assert!(pending
        .run(prompt, "draft-1", |_, _, _| panic!("unapproved"))
        .is_err());
    let mut responses = [
        r#"{"blocked":"No declaration matches the question."}"#,
        LOOK,
        r#"{"finish":true}"#,
        r#"{"file":1,"line":1,"change":"Handle empty input.","reason":"Empty input fails."}"#,
    ]
    .into_iter();
    let (reply, review) = pending
        .run(prompt, scope, |request, _, _| {
            assert_eq!(
                request.contains("Start by reading"),
                !request.starts_with("No more lookups")
            );
            Ok(responses.next().unwrap().into())
        })
        .unwrap();
    assert!(review.is_none());
    assert_eq!(reply["suggestedFile"], "a.rs");
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn first() {}\n"
    );
    assert!(pending
        .recommendation(&json!({"reply":"blocked"}))
        .is_none());
    let (id, suggestion) = pending.recommendation(&reply).unwrap();
    assert!(suggestion.suggested && suggestion.targets.is_none());
    assert_eq!(suggestion.goal, "Handle empty input.");
    assert_eq!(suggestion.paths, ["a.rs"]);
    assert_eq!(id, scope);
}

#[test]
fn discovery_can_trace_a_complete_outcome_across_files_in_one_round() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn direction() {}\nfn render() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn render_test() {}\n").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    snapshot.purpose = Purpose::Discovery;
    let preview = snapshot
        .preview(
            "Build toward the project direction.\n\nProject direction\nRender errors",
            "",
        )
        .unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    assert!(prompt.contains("one complete user outcome") && prompt.contains("render_test"));
    assert!(!prompt.contains("fn direction"));
    let mut rows = Evidence::default();
    let mut calls = 0;
    let reply = snapshot.investigate(&mut false, prompt, &mut rows, |request, update, _| {
        calls += 1;
        if calls == 1 {
            return Ok(r#"{"lookups":[["read",1,2],["read",2,1]]}"#.into());
        }
        assert!(request.contains("fn render() {}") && request.contains("fn render_test() {}"));
        assert!(update.contains("Read a.rs") && update.contains("Read b.rs"));
        Ok(r#"{"file":1,"line":2,"change":"Render errors and cover that behavior.","reason":"No error display.","support":[[2,1]]}"#.into())
    }).unwrap();
    assert_eq!(calls, 2);
    assert_eq!(reply["suggestedFile"], "a.rs");
    assert!(rows.excerpts[1].recommended);
    assert_eq!(rows.citation(1, 1), None);
}

#[test]
fn discovery_can_repair_a_bad_suggestion_without_searching_again_or_replaying_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.txt"), "observed\nnot inspected\n").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "txt", None).unwrap();
    snapshot.purpose = Purpose::Discovery;
    let preview = snapshot.preview("Review", "").unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    for (second, last, succeeds) in [
        (
            json!({"file":1,"line":1,"change":"rejected content","reason":""}),
            SUGGEST,
            true,
        ),
        (
            json!({"file":1,"line":2,"change":"rejected content","reason":"why"}),
            SUGGEST,
            true,
        ),
        (
            json!({"file":1,"line":1,"change":"rejected content","reason":"x".repeat(1601)}),
            LOOK,
            false,
        ),
    ] {
        let mut calls = 0;
        let mut rows = Evidence::default();
        let answer = snapshot.investigate(&mut false, prompt, &mut rows, |p, step, _| {
            calls += 1;
            Ok(match calls {
                1 => r#"{"lookup":["read",1,1,1]}"#.into(),
                2 => second.to_string(),
                3 => {
                    assert!(step.contains("Rechecking earlier evidence"));
                    assert!(p.starts_with("No more lookups") && p.contains("observed"));
                    assert!(!p.contains("rejected content") && !p.contains("not inspected"));
                    last.into()
                }
                _ => panic!("extra request"),
            })
        });
        assert_eq!(calls, 3);
        assert_eq!(answer.is_ok(), succeeds);
        assert_eq!(rows.excerpts.len(), 1);
    }
}

#[test]
fn a_discovery_group_needs_the_right_scope_and_every_lookup_must_be_valid() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn first() {}\n").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    for (purpose, action) in [
        (
            Purpose::Discovery,
            r#"{"lookups":[["read",1,1],["read",2,1]]}"#,
        ),
        (
            Purpose::Discovery,
            r#"{"lookups":[["read",1,1],["write",1,1]]}"#,
        ),
        (Purpose::Discovery, r#"{"lookups":[]}"#),
        (Purpose::Task, r#"{"lookups":[["read",1,1]]}"#),
        (Purpose::Question, r#"{"lookups":[["read",1,1]]}"#),
    ] {
        snapshot.purpose = purpose;
        let preview = snapshot.preview("Inspect", "").unwrap();
        let mut rows = Evidence::default();
        let mut calls = 0;
        assert!(snapshot
            .investigate(
                &mut false,
                preview["prompt"].as_str().unwrap(),
                &mut rows,
                |_, _, _| {
                    calls += 1;
                    Ok(action.into())
                }
            )
            .is_err());
        assert_eq!(calls, 1);
        assert!(rows.excerpts.is_empty());
    }
}

#[test]
fn discovery_never_presents_a_guess_from_names_as_a_finding() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("movement.rs"), "fn clamp(n: i32) -> i32 { n }\n").unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    snapshot.purpose = Purpose::Discovery;
    let preview = snapshot.preview("Inspect the workflow", "").unwrap();
    let prompt = preview["prompt"].as_str().unwrap();
    let mut calls = 0;
    let problem = snapshot
        .investigate(&mut false, prompt, &mut Evidence::default(), |p, _, _| {
            calls += 1;
            assert!(!p.contains("fn clamp") && !p.contains("No bodies available"));
            if calls == 2 {
                assert!(p.contains("No source lines have been inspected"));
            }
            Ok(r#"{"blocked":"No bodies available"}"#.into())
        })
        .unwrap_err();
    assert_eq!(calls, 2);
    assert!(problem.contains("No source lines were inspected"));
    let mut replies = [LOOK, r#"{"blocked":"No caller is included"}"#].into_iter();
    let honest = snapshot
        .investigate(&mut false, prompt, &mut Evidence::default(), |_, _, _| {
            Ok(replies.next().unwrap().into())
        })
        .unwrap();
    assert_eq!(honest["reply"], "No caller is included");
}

#[test]
fn retry_keeps_read_only_context_but_requires_a_new_grant() {
    use crate::desktop::{dispatch, tests::DISPATCH_TEST, Session, SESSION};
    let _guard = DISPATCH_TEST.lock().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn context() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn target() {}\n").unwrap();
    let (mut pending, mut prompt, original) = iterative_task(&root, true);
    let grant = pending
        .restrict_draft(&mut prompt, &original, "[2]", false)
        .unwrap();
    let retry = json!(pending.retry_task().unwrap().1);
    assert_eq!(retry["targets"], json!([2]));
    assert_eq!(retry["paths"], json!(["a.rs", "b.rs"]));
    let record = pending.into_record();
    let mut request = json!({"op":"snapshot","root":root,"scope":"","purpose":"task","answer":"Follow up","refresh":record.id,"carry":"","iterative":"no"});
    {
        let mut state = SESSION.lock().unwrap();
        *state = Session::default();
        state.open_threads(&root).unwrap();
        state.thread.last_task = Some(record);
    }
    assert!(dispatch(&request).is_err());
    request["iterative"] = json!("yes");
    fs::write(root.join("a.rs"), "fn changed() {}\n").unwrap();
    let result = dispatch(&request).unwrap();
    assert_eq!(result["targetNames"], "b.rs");
    assert_eq!(result["canAdd"], "no");
    assert!(result["files"].as_str().unwrap().contains("changed"));
    assert_ne!(result["draftScope"], grant["draftScope"]);
    assert!(result["prompt"]
        .as_str()
        .unwrap()
        .contains("ONLY file numbers [2]"));
    assert!(result["targetNumbers"].is_null());
    for op in ["restrict_draft", "replace_targets"] {
        assert!(dispatch(&json!({"op":op,"scope":result["draftScope"],"prompt":result["prompt"],"targets":"[1,2]"})).is_err());
    }
    dispatch(&json!({"op":"cancel"})).unwrap();
    *SESSION.lock().unwrap() = Session::default();
}

#[test]
fn alternatives_read_current_files_without_granting_draft_or_consuming_the_first_choice() {
    use crate::desktop::{dispatch, tests::DISPATCH_TEST, Session, SESSION};
    let _guard = DISPATCH_TEST.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn before() {}").unwrap();
    let (mut pending, _, _) = iterative_task(&root, false);
    pending.snapshot.purpose = Purpose::Discovery;
    let (id, suggestion) = pending
        .recommendation(&json!({"change":"Prior suggestion."}))
        .unwrap();
    let mut request = json!({"op":"snapshot","root":root,"scope":"","purpose":"discovery",
        "answer":"Different approach","refresh":"","carry":"","iterative":"no",
        "liveRetry":id,"retryPaths":json!(suggestion.paths).to_string()});
    {
        let mut state = SESSION.lock().unwrap();
        *state = Session::default();
        state.open_threads(&root).unwrap();
        state.thread.retries.insert(id.to_owned(), suggestion);
    }
    fs::write(root.join("a.rs"), "fn after() {}").unwrap();
    fs::write(root.join("b.rs"), "fn unrelated() {}").unwrap();
    for (key, value) in [
        ("iterative", "yes"),
        ("related", "yes"),
        ("carry", id),
        ("retryPaths", "[]"),
    ] {
        let mut bad = request.clone();
        bad[key] = json!(value);
        assert!(dispatch(&bad).is_err());
    }
    let alternative = dispatch(&request).unwrap();
    assert!(alternative["draftScope"].is_null());
    assert!(alternative["files"].as_str().unwrap().contains("after"));
    assert!(!alternative.to_string().contains("unrelated"));
    assert!(!alternative.to_string().contains("Prior suggestion."));
    dispatch(&json!({"op":"cancel"})).unwrap();
    request["purpose"] = json!("task");
    request["iterative"] = json!("yes");
    let task = dispatch(&request).unwrap();
    assert!(task["draftScope"].is_string());
    assert_ne!(task["scope"], alternative["scope"]);
    assert!(task["allowRelated"].is_null());
    dispatch(&json!({"op":"cancel"})).unwrap();
    *SESSION.lock().unwrap() = Session::default();
}

#[test]
fn live_retry_can_locate_recent_reads_without_copying_code_or_permissions() {
    use crate::desktop::{dispatch, tests::DISPATCH_TEST, Session, SESSION};
    let _guard = DISPATCH_TEST.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "// alpha\n// beta\n// gamma\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        r#"{"lookup":["read",1,2,2]}"#,
        r#"{"lookup":["read",1,3,3]}"#,
    ]
    .into_iter();
    assert!(task
        .run(&prompt, &scope, |_, _, _| {
            replies
                .next()
                .map(String::from)
                .ok_or_else(|| "interrupted".into())
        })
        .is_err());
    let (id, retry) = task.retry_task().unwrap();
    let mut request = json!({"op":"snapshot","root":root,"scope":"","purpose":"task","answer":"goal",
        "refresh":"","carry":"","iterative":"yes","liveRetry":id,"retryPaths":json!(retry.paths).to_string()});
    {
        let mut state = SESSION.lock().unwrap();
        *state = Session::default();
        state.open_threads(&root).unwrap();
        state.thread.retries.insert(id.to_owned(), retry);
        state.thread.last_task = Some(task.into_record());
    }
    let details = dispatch(&request).unwrap();
    let prompt = details["prompt"].as_str().unwrap();
    assert_eq!(details["retryReads"], "a.rs  2–2");
    assert!(prompt.contains("[[1,2,2]]") && !prompt.contains("beta") && !prompt.contains("gamma"));
    assert_ne!(details["draftScope"], scope);
    assert!(SESSION
        .lock()
        .unwrap()
        .investigation
        .as_ref()
        .unwrap()
        .rows
        .excerpts
        .is_empty());
    dispatch(&json!({"op":"cancel"})).unwrap();
    request["answer"] = json!("Changed goal");
    assert!(dispatch(&request).unwrap()["retryReads"].is_null());
    dispatch(&json!({"op":"cancel"})).unwrap();
    request["answer"] = json!("goal");
    fs::write(root.join("a.rs"), "// edited\n").unwrap();
    assert!(dispatch(&request).unwrap()["retryReads"].is_null());
    dispatch(&json!({"op":"cancel"})).unwrap();
    *SESSION.lock().unwrap() = Session::default();
}

#[test]
fn prior_turn_retry_is_thread_bound_and_reopens_only_the_displayed_inputs() {
    use crate::desktop::{dispatch, tests::DISPATCH_TEST, Session, SESSION};
    let _guard = DISPATCH_TEST.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn context() {}").unwrap();
    fs::write(root.join("b.rs"), "fn target() {}").unwrap();
    let (mut pending, mut prompt, scope) = iterative_task(&root, true);
    let grant = pending
        .restrict_draft(&mut prompt, &scope, "[2]", false)
        .unwrap();
    let (id, retry) = pending.retry_task().unwrap();
    let paths = json!(retry.paths).to_string();
    let (a, b) = {
        let mut state = SESSION.lock().unwrap();
        *state = Session::default();
        let current = state.open_threads(&root).unwrap().to_owned();
        state.thread.retries.insert(id.to_owned(), retry);
        let next = state
            .switch_thread(&json!({"root":root,"current":current,"target":"new","draft":""}))
            .unwrap();
        (current, next["thread"].clone())
    };
    let request = json!({"op":"snapshot","root":root,"scope":"","purpose":"task","answer":"Follow up",
        "refresh":"","carry":"","iterative":"yes","liveRetry":id,"retryPaths":paths});
    assert!(dispatch(&request).is_err());
    SESSION
        .lock()
        .unwrap()
        .switch_thread(&json!({"root":root,"current":b,"target":a,"draft":"other"}))
        .unwrap();
    for (key, value) in [
        ("retryPaths", json!("[\"b.rs\",\"a.rs\"]")),
        ("entry", json!("1")),
        ("liveRetry", json!("wrong")),
        ("carry", json!(id)),
        ("iterative", json!("no")),
    ] {
        let mut changed = request.clone();
        changed[key] = value;
        assert!(dispatch(&changed).is_err());
    }
    fs::write(root.join("a.rs"), "fn fresh() {}").unwrap();
    fs::write(root.join("c.rs"), "fn unrelated() {}").unwrap();
    let result = dispatch(&request).unwrap();
    assert_eq!(result["targetNames"], "b.rs");
    assert_eq!(result["canAdd"], "no");
    assert!(result["files"].as_str().unwrap().contains("fresh"));
    assert!(!result.to_string().contains("unrelated"));
    assert_ne!(result["draftScope"], grant["draftScope"]);
    dispatch(&json!({"op":"cancel"})).unwrap();
    *SESSION.lock().unwrap() = Session::default();
}

#[test]
fn reading_four_files_together_can_reach_the_same_lines_as_reading_each_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for file in 1..=4 {
        let code = format!(
            "{}fn target_{file}() {{}}\n",
            "// Some context for the next function\n".repeat(79)
        );
        fs::write(root.join(format!("{file}.rs")), code).unwrap();
    }
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut calls = 0;
    let (fields, _) = task.run(&prompt, &scope, |sent, _, _| {
        calls += 1;
        assert!(sent.len() <= TASK_BYTES);
        Ok(match calls {
            1 => r#"{"lookups":[["read",1,1,80],["read",2,1,80],["read",3,1,80],["read",4,1,80]]}"#,
            2 => {
                for file in 1..=4 {
                    assert!(sent.contains(&format!("fn target_{file}()")));
                }
                r#"{"edit":4,"version":0,"spans":[{"first":80,"last":80,"lines":["fn changed() {}"]}],"summary":"Changed the last function."}"#
            }
            _ => panic!("unnecessary follow-up"),
        }.into())
    }).unwrap();
    assert!(fields["proposed"]
        .as_str()
        .unwrap()
        .ends_with("fn changed() {}\n"));
}

#[test]
fn busy_searches_age_out_before_editable_reads_without_losing_the_latest_group() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let facts = (1..=20)
        .map(|n| format!("// evidence-{n:02} search result\n").repeat(240))
        .collect::<String>();
    fs::write(root.join("b.rs"), facts).unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut turn = 0;
    let (fields, _) = task.run(&prompt, &scope, |sent, _, _| {
        turn += 1;
        assert!(sent.len() <= TASK_BYTES);
        Ok(match turn {
            1 => LOOK.into(),
            2..=17 => json!({"lookup":["find",format!("evidence-{:02}",turn-1)]}).to_string(),
            18 => r#"{"lookups":[["find","evidence-17"],["find","evidence-18"],["find","evidence-19"],["find","evidence-20"]]}"#.into(),
            19 => {
                assert!(sent.contains("fn old()"));
                assert!(!sent.contains("evidence-01"));
                for n in 17..=20 {
                    assert!(sent.contains(&format!("evidence-{n} search result")));
                }
                r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn kept() {}"]}]}"#.into()
            }
            20 => FINISH.into(),
            _ => panic!("unexpected request"),
        })
    }).unwrap();
    assert_eq!(fields["proposed"], "fn kept() {}\n");
}

#[test]
fn repeated_reads_do_not_crowd_out_other_current_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::write(root.join("b.rs"), "// other facts\n".repeat(800)).unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, true);
    let mut calls = 0;
    let (_, review) = task
        .run(&prompt, &scope, |sent, _, _| {
            calls += 1;
            assert!(sent.len() <= INVESTIGATION_BYTES);
            match calls {
                1 => Ok(LOOK.into()),
                12 => {
                    assert_eq!(sent.matches("Read file 2 version 0").count(), 1);
                    assert!(sent.contains("Already in context") && sent.contains("fn old()"));
                    Ok(STAGE.into())
                }
                13 => {
                    assert!(!sent.contains("Read file 1 version 0"));
                    Ok(FINISH.into())
                }
                _ => Ok(r#"{"lookup":["read",2,1]}"#.into()),
            }
        })
        .unwrap();
    assert!(review.is_some());
    assert_eq!(task.rows.excerpts.len(), 2);
}

#[test]
fn task_reviews_the_whole_set_including_a_reserved_file_before_one_apply() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn b() {}\n").unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    let mut snapshot = Snapshot::read(&root, ".", "rs", None).unwrap();
    snapshot.purpose = Purpose::Task;
    snapshot.draft_set = true;
    assert_eq!(snapshot.draft_limit(), 1);
    snapshot.allow_related = true;
    let mut details = snapshot.preview_mode("goal", "", true).unwrap();
    assert_eq!(details["draftLimit"], "6");
    assert!(details["prompt"]
        .as_str()
        .unwrap()
        .contains("up to 6 approved files"));
    let mut task = Pending::new(
        snapshot,
        Evidence::default(),
        &mut details,
        root.clone(),
        "goal",
        "",
        String::new(),
    );
    task.reserve_source("tests/new.rs", &mut details).unwrap();
    let mut replies = [
        r#"{"lookups":[["read",1,1],["read",2,1]]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new_a() {}"]}]}"#,
        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new_b() {}"]}]}"#,
        r#"{"create":"fn extra() {}","summary":"Added a third file."}"#,
    ]
    .into_iter();
    let (mut result, review) = task
        .run(
            details["prompt"].as_str().unwrap(),
            details["draftScope"].as_str().unwrap(),
            |_, _, _| Ok(replies.next().unwrap().into()),
        )
        .unwrap();
    assert!(!root.join("tests/new.rs").exists());
    let review = review.unwrap();
    assert_eq!(review.seeds().len(), 3);
    assert_eq!(review.suggested_cargo_suite(), "project");
    assert_eq!(review.seeds()[0].file, "tests/new.rs");
    let members: Vec<Value> = serde_json::from_str(result["companions"].as_str().unwrap()).unwrap();
    assert_eq!(members.len(), 2);
    result["approveAll"] = json!("yes");
    let (_, receipt) = review.apply(&result).unwrap();
    receipt.verify(&root).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn new_a() {}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("b.rs")).unwrap(),
        "fn new_b() {}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("tests/new.rs"))
            .unwrap()
            .trim(),
        "fn extra() {}"
    );
    fs::write(root.join("b.rs"), "changed").unwrap();
    assert!(receipt.verify(&root).is_err());
}

#[test]
fn reserved_source_and_existing_edits_share_the_same_draft_limit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn b() {}\n").unwrap();
    fs::create_dir(root.join("tests")).unwrap();

    let both = r#"{"lookups":[["read",1,1],["read",2,1]]}"#;
    let a = r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new_a() {}"]}]}"#;
    let b = r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new_b() {}"]}]}"#;
    let create = r#"{"create":"fn extra() {}"}"#;
    let submit = r#"{"create":"fn extra() {}","summary":"Added a third file."}"#;
    for actions in [[both, a, b, submit], [both, create, a, b]] {
        let (mut task, prompt, scope) = iterative_task(&root, true);
        let mut details = json!({"prompt":prompt});
        task.reserve_source("tests/new.rs", &mut details).unwrap();
        let mut replies = actions.into_iter();
        let (fields, staged) = task
            .run(
                details["prompt"].as_str().unwrap(),
                &scope,
                |prompt, _, _| {
                    if let Some(action) = replies.next() {
                        return Ok(action.into());
                    }
                    assert!(prompt.contains("No permission for another draft file"));
                    assert!(!prompt.contains("Added a third file"));
                    Ok(r#"{"blocked":"Additional work needs another target."}"#.into())
                },
            )
            .unwrap();
        let proposed = staged.unwrap().proposed_hashes();
        assert_eq!(proposed.len(), 2);
        assert!(proposed.contains_key("a.rs"));
        assert_eq!(proposed.contains_key("b.rs"), actions[1] == a);
        assert_eq!(proposed.contains_key("tests/new.rs"), actions[1] == create);
        assert!(fields["interruption"]
            .as_str()
            .unwrap()
            .contains("Additional work"));
        assert!(replies.next().is_none());
        assert!(!root.join("tests/new.rs").exists());
        assert_eq!(
            fs::read_to_string(root.join("a.rs")).unwrap(),
            "fn a() {}\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("b.rs")).unwrap(),
            "fn b() {}\n"
        );
    }
}

#[test]
fn crowded_search_finds_the_partner_without_authorizing_unseen_lines() {
    let files = vec![
        (
            "first.rs".to_owned(),
            format!(
                "{}\n{}",
                "token".repeat(950),
                "token in first\n".repeat(200)
            ),
        ),
        (
            "partner.swift".to_owned(),
            "import SwiftUI\nlet token = value\n".to_owned(),
        ),
    ];
    for limit in [1500, LOOKUP_BYTES, 6000] {
        let mut rows = Evidence::default();
        let (result, activity) =
            Snapshot::lookup_with_limit(&files, &[json!("find"), json!("TOKEN")], &mut rows, limit)
                .unwrap();
        assert!(result.contains("[1,201,1]") && result.contains("[2,1,2]"));
        assert!(result.contains("let token = value") && !result.contains(&"token".repeat(950)));
        assert!(result.len() <= limit + "Result truncated.\n".len());
        assert!(activity.contains("Result truncated"));
        assert!(rows
            .excerpts
            .iter()
            .all(|row| !row.direct_read && !row.nonblank.contains(&1)));
        assert!(rows
            .excerpts
            .iter()
            .any(|row| row.file == 2 && row.nonblank.contains(&2)));
    }
    let mut rows = Evidence::default();
    let (result, _) = Snapshot::lookup(
        &files,
        &[json!("find"), json!("token"), json!(2)],
        &mut rows,
    )
    .unwrap();
    assert_eq!(
        result,
        "File 2 \"partner.swift\"\n[2,\"let token = value\"]\n"
    );
    for file in [json!(0), json!(3), json!("1")] {
        assert!(
            Snapshot::lookup(&files, &[json!("find"), json!("token"), file], &mut rows).is_err()
        );
    }
    assert_eq!(rows.excerpts.len(), 1);
}

#[test]
fn search_locations_without_source_do_not_count_as_inspection() {
    let files = vec![("big.rs".to_owned(), "needle".repeat(500))];
    let mut rows = Evidence::default();
    let (result, _) =
        Snapshot::lookup(&files, &[json!("find"), json!("needle")], &mut rows).unwrap();
    assert!(result.contains("[1,1,1]") && !result.contains("needle"));
    assert!(rows.excerpts.is_empty());
    assert!(!rows.reusable());
}

#[test]
fn crowded_search_maps_fit_a_group_and_expire_when_a_draft_changes() {
    let files: Vec<_> = (1..=96)
        .map(|n| (format!("{n}.rs"), "token\n".repeat(120)))
        .collect();
    let mut rows = Evidence::default();
    let (result, _) =
        Snapshot::lookup_with_limit(&files, &[json!("find"), json!("token")], &mut rows, 550)
            .unwrap();
    assert!(result.len() <= 550 + "Result truncated.\n".len());
    assert!(result.contains("Matching files: 1 2 ") && result.contains(" 96 "));
    assert_eq!(rows.excerpts.len(), result.matches("File ").count());
    assert!(rows
        .excerpts
        .iter()
        .all(|r| result.contains(&r.text) && !r.direct_read));

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("a.rs"),
        format!("fn old() {{}}\n// {}\n", "token".repeat(1400)),
    )
    .unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        r#"{"lookups":[["find","token"],["read",1,1,1]]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn new() {}"]}]}"#,
        FINISH,
    ]
    .into_iter();
    let (_, review) = task
        .run(&prompt, &scope, |sent, _, _| {
            let action = replies.next().unwrap();
            if action.starts_with(r#"{"edit":"#) {
                assert!(sent.contains("[1,1,2]"));
            }
            if action == FINISH {
                assert!(!sent.contains("[1,1,2]"));
            }
            Ok(action.into())
        })
        .unwrap();
    assert!(replies.next().is_none() && review.is_some());
}

#[test]
fn invalid_lookup_positions_retry_without_using_the_rest_of_the_group() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn original() {}\n// unrelated").unwrap();
    for malformed in [
        json!(["read", 1, 0]),
        json!(["read", "1", 1]),
        json!(["read", 1, 2, 1]),
        json!(["find", "term", "a.rs"]),
    ] {
        let (mut task, prompt, scope) = iterative_task(&root, false);
        let bad = json!({"lookups":[["read",1,2],malformed]}).to_string();
        let mut actions = [
            bad.as_str(),
            r#"{"lookup":["read",1,1,1]}"#,
            r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn fixed() {}"]}],"summary":"Renamed."}"#
        ].into_iter();
        let (_, review) = task
            .run(&prompt, &scope, |sent, _, _| {
                let reply = actions.next().unwrap();
                if reply.starts_with(r#"{"lookup":"#) {
                    assert!(sent.contains("positive integer") && !sent.contains("original()"));
                }
                assert!(!sent.contains("// unrelated"));
                Ok(reply.into())
            })
            .unwrap();
        assert!(actions.next().is_none() && review.is_some());
    }
}

#[test]
fn returning_a_draft_to_original_can_continue_without_submitting_or_reusing_stale_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    fs::write(root.join("b.rs"), "fn other() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, true);
    let mut start = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn wrong() {}"]}]}"#,
        FINISH,
        FINISH,
    ]
    .into_iter();
    let (_, review) = task
        .run(&prompt, &scope, |_, _, _| Ok(start.next().unwrap().into()))
        .unwrap();
    let previous = review.unwrap();
    for switch in [true, false] {
        let (mut next, prompt, grant) = iterative_task(&root, true);
        let mut details = json!({"prompt":prompt});
        next.resume(&previous, &mut details).unwrap();
        next.previous = Some(previous.proposed_hashes());
        let mut n = 0;
        let (out, review) = next.run(details["prompt"].as_str().unwrap(), &grant, |sent, live, _| {
            n += 1;
            let reply = match n {
                1 => LOOK,
                2 => r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn old() {}"]}],"summary":"all fixed"}"#,
                3 => {
                    assert!(live.contains("Removed draft"));
                    assert!(!sent.contains("fn wrong") && !sent.contains("all fixed"));
                    r#"{"edit":1,"version":2,"spans":[{"first":1,"last":1,"lines":["fn stale() {}"]}]}"#
                }
                4 => {
                    assert!(live.contains("Read file 1 first"));
                    r#"{"lookups":[["read",1,1],["read",2,1]]}"#
                }
                5 => {
                    assert!(sent.contains("Read file 1 version 2") && !sent.contains("fn stale"));
                    if switch {
                        r#"{"edit":2,"version":0,"spans":[{"first":1,"last":1,"lines":["fn right() {}"]}]}"#
                    } else {
                        r#"{"edit":1,"version":2,"spans":[{"first":1,"last":1,"lines":["fn right() {}"]}]}"#
                    }
                }
                6 | 7 => FINISH,
                _ => unreachable!(),
            };
            Ok(reply.into())
        }).unwrap();
        assert!(review.is_some() && out["companions"].is_null());
        assert_eq!(out["draftPath"], if switch { "b.rs" } else { "a.rs" });
        assert_eq!(out["proposed"], "fn right() {}\n");
    }
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("b.rs")).unwrap(),
        "fn other() {}\n"
    );
}

#[test]
fn identical_replacement_during_repair_keeps_the_version_and_rejects_its_summary() {
    use crate::desktop::check::CheckedInputs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn broken() {}"]}]}"#,
        FINISH,
    ]
    .into_iter();
    let (_, review) = task
        .run(&prompt, &scope, |_, _, _| {
            Ok(replies.next().unwrap().into())
        })
        .unwrap();
    let mut prior = review.unwrap();
    prior.record_check(
        prior.fields()["review"].as_str().unwrap(),
        CheckedInputs {
            digest: "a".repeat(64),
            library_only: true,
            success: false,
            swift: false,
            standalone: None,
            parent_module: false,
        },
    );
    let (mut retry, prompt, grant) = iterative_task_with_output(&root, false, "test failed");
    let mut details = json!({"prompt":prompt});
    retry.resume(&prior, &mut details).unwrap();
    retry.previous = Some(prior.proposed_hashes());
    let mut replies = [
        LOOK,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn broken() {}"]}],"note":"incorrectly done","summary":"incorrectly done"}"#,
        r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["fn fixed() {}"]}],"summary":"changed function"}"#,
    ].into_iter().enumerate();
    let (out, _) = retry
        .run(
            details["prompt"].as_str().unwrap(),
            &grant,
            |sent, update, _| {
                let (index, reply) = replies.next().unwrap();
                if index == 2 {
                    assert!(update.contains("Edit rejected") && update.contains("no change"));
                    assert!(sent.contains("version 1") && !sent.contains("incorrectly done"));
                }
                Ok(reply.into())
            },
        )
        .unwrap();
    assert_eq!(out["proposed"], "fn fixed() {}\n");
    assert!(!out["activity"]
        .as_str()
        .unwrap()
        .contains("incorrectly done"));
    assert_eq!(
        fs::read_to_string(root.join("a.rs")).unwrap(),
        "fn old() {}\n"
    );
}

#[test]
#[ignore = "requires a local Swift compiler and retains the sandbox copy"]
fn interrupted_retry_keeps_the_matching_failure_without_reviving_the_old_draft() {
    use crate::desktop::edit::Edit;
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
        .canonicalize()
        .unwrap();
    let scratch = std::path::PathBuf::from(std::env::var_os("PI_MAX_CHECK_FIXTURES").unwrap())
        .canonicalize()
        .unwrap();
    assert!(scratch.starts_with(&home) && scratch != home);
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let root = dir.path();
    fs::write(root.join("Title.swift"), "// original\n").unwrap();
    let prior = Edit::open(root, "Title.swift", "goal", "", "")
        .unwrap()
        .review(
            &json!({"first":1,"last":1,"lines":["struct Title { let label: Int; init() {} }"]})
                .to_string(),
        )
        .unwrap();
    let prepare = || {
        let mut snapshot = Snapshot::read(root, ".", "swift", None).unwrap();
        snapshot.purpose = Purpose::Task;
        let mut details = snapshot.preview_mode("goal", "", true).unwrap();
        let mut task = Pending::new(
            snapshot,
            Evidence::default(),
            &mut details,
            root.into(),
            "goal",
            "",
            String::new(),
        );
        task.previous = Some(prior.proposed_hashes());
        task.resume(&prior, &mut details).unwrap();
        let scope = details["draftScope"].as_str().unwrap();
        let mut prompt = details["prompt"].as_str().unwrap().to_owned();
        let preview = task.preview_tests(&home, scope, "swift").unwrap();
        task.choose_tests(preview["testGrant"].as_str().unwrap(), scope, &mut prompt)
            .unwrap();
        task.enable_steering(scope).unwrap();
        (task, prompt, scope.to_string())
    };
    let (mut task, prompt, scope) = prepare();
    let mut actions = [LOOK, r#"{"test":true}"#].into_iter();
    let (fields, next) = task
        .run(&prompt, &scope, |_, _, _| {
            actions
                .next()
                .map(String::from)
                .ok_or_else(|| "interrupted".into())
        })
        .unwrap();
    assert!(next.is_none() && fields["review"].is_null() && fields["error"] == "interrupted");
    let logs: Value = serde_json::from_str(fields["taskChecks"].as_str().unwrap()).unwrap();
    assert!(logs[0]["repair"].as_str().unwrap().contains("label"));

    // A last-turn fix gets its first check or a recheck, never a submission.
    for (early_check, expected) in [
        (false, "Checking drafts before the task limit"),
        (true, "Rechecking changed drafts before the task limit"),
    ] {
        let (mut task, prompt, scope) = prepare();
        let mut turn = 0;
        let (fields, next) = task.run(&prompt, &scope, |_, _, _| {
            turn += 1;
            Ok(match turn {
                2 | 3 if early_check => r#"{"test":true}"#,
                agent::TURNS => r#"{"edit":1,"version":1,"spans":[{"first":1,"last":1,"lines":["struct Title { let label = 1 }"]}]}"#,
                _ => LOOK,
            }.into())
        }).unwrap();
        assert_eq!(turn, agent::TURNS);
        assert!(next.unwrap().interrupted);
        assert_eq!(fields["taskTested"], "yes");
        assert_eq!(fields["interruption"], "Task budget reached.");
        let activity = fields["activity"].as_str().unwrap();
        assert_eq!(activity.matches(expected).count(), 1);
        assert!(activity.contains("Exited successfully"));
    }
    assert_eq!(
        fs::read_to_string(root.join("Title.swift")).unwrap(),
        "// original\n"
    );
}

#[test]
fn a_failed_draft_retry_distinguishes_actual_checks_from_pasted_or_inherited_claims() {
    use crate::desktop::check::CheckedInputs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("a.rs"), "fn old() {}\n").unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        LOOK,
        r#"{"edit":1,"version":0,"spans":[{"first":1,"last":1,"lines":["fn proposed() {}"]}]}"#,
        FINISH,
    ]
    .into_iter();
    let (_, review) = task
        .run(&prompt, &scope, |_, _, _| {
            Ok(replies.next().unwrap().into())
        })
        .unwrap();
    let mut prior = review.unwrap();
    prior.prior_failures.insert("Project tests".into());
    let record = |success| CheckedInputs {
        digest: "a".repeat(64),
        library_only: true,
        success,
        swift: false,
        standalone: None,
        parent_module: false,
    };
    let fields = prior.fields();
    let id = fields["review"].as_str().unwrap();
    for step in ["inherited", "no excerpt", "failed", "passed"] {
        if step == "no excerpt" {
            prior.record_check(id, record(false));
        }
        if step == "passed" {
            prior.record_check(id, record(true));
        }
        let excerpt = if step == "no excerpt" {
            ""
        } else {
            "Edited excerpt: Project tests failed"
        };
        let (mut retry, prompt, grant) = iterative_task_with_output(&root, false, excerpt);
        let mut details = json!({"prompt":prompt});
        retry.resume(&prior, &mut details).unwrap();
        retry.previous = Some(prior.proposed_hashes());
        let initial = details["prompt"].as_str().unwrap();
        assert_eq!(
            initial.contains("Native check record: Library only"),
            step == "failed"
        );
        assert_eq!(
            initial.contains("Edited excerpt: Project tests failed"),
            !excerpt.is_empty()
        );
        assert!(!initial
            .lines()
            .any(|s| s.starts_with("Native check record:") && s.contains("Project tests")));
        assert!(!initial.contains(&record(false).digest));
        let mut calls = 0;
        let (out, _) = retry
            .run(initial, &grant, |sent, _, _| {
                calls += 1;
                if calls > 1 {
                    assert!(
                        sent.contains("byte-for-byte unchanged")
                            && sent.contains("Native check record: Library only")
                    );
                }
                Ok(FINISH.into())
            })
            .unwrap();
        assert_eq!(calls, if step == "failed" { 2 } else { 1 });
        assert_eq!(out["unchanged"], "yes");
    }
}

#[test]
fn nested_reads_use_one_current_excerpt_without_bridging_gaps_or_upgrading_searches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(
        root.join("a.rs"),
        "// one\n// two\n// three\n// four\n// five\n// six\n",
    )
    .unwrap();
    let (mut task, prompt, scope) = iterative_task(&root, false);
    let mut replies = [
        r#"{"lookup":["read",1,2,2]}"#,
        r#"{"lookup":["read",1,1,3]}"#,
        r#"{"lookup":["read",1,2,3]}"#,
        r#"{"lookups":[["find","four"],["read",1,5,6]]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":4,"last":4,"lines":["// denied"]}]}"#,
        r#"{"edit":1,"version":0,"spans":[{"first":2,"last":2,"lines":["// revised"]}],"summary":"Edited line two."}"#
    ].into_iter().enumerate();
    let (result, _) = task
        .run(&prompt, &scope, |sent, _, _| {
            let (i, action) = replies.next().unwrap();
            if i >= 2 {
                assert_eq!(sent.matches("// two").count(), 1);
                assert!(sent.contains("lines 1–3") && !sent.contains("lines 2–2"));
                assert!(sent.rfind("Task reminder").unwrap() > sent.rfind("// two").unwrap());
            }
            if i == 3 {
                assert!(sent.contains("0 new lines"));
            }
            if i == 5 {
                assert!(sent.contains("Edit rejected"));
            }
            Ok(action.into())
        })
        .unwrap();
    assert!(replies.next().is_none());
    assert_eq!(
        result["proposed"],
        "// one\n// revised\n// three\n// four\n// five\n// six\n"
    );
}
