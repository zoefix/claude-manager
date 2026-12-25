use super::*;

const HOME: &str = "/home/george";
const PATH: &str = "/home/george/.claude/CLAUDE.md";

// Claude Code's file, for all tests but those of Codex's at the end.

fn parse_read(stdout: &[u8]) -> Result<Instructions> {
    super::parse_read(Provider::Claude, stdout)
}

fn parse_write(stdout: &[u8], content: String) -> Result<Instructions> {
    super::parse_write(Provider::Claude, stdout, content)
}

fn request(content: &str, expected: Option<&str>) -> Result<Bytes> {
    super::request(Provider::Claude, content, expected)
}

fn command(operation: &str) -> String {
    super::command(Provider::Claude, operation)
}

fn answer(header: &str, body: &[u8]) -> Vec<u8> {
    let mut stdout = header.as_bytes().to_vec();
    stdout.push(b'\n');
    stdout.extend_from_slice(body);
    stdout
}

#[test]
fn reads_missing_and_present_files_with_their_path() {
    let missing = parse_read(&answer(r#"{"state":"missing","home":"/home/george"}"#, b"")).unwrap();
    assert_eq!(missing.path, PATH);
    assert_eq!(missing.content, None);
    assert_eq!(missing.revision(), None);

    let body = "# 規則\n\n- 用繁體中文回覆\n";
    let present = parse_read(&answer(
        r#"{"state":"present","home":"/home/george/"}"#,
        body.as_bytes(),
    ))
    .unwrap();
    assert_eq!(present.path, PATH);
    assert_eq!(present.content.as_deref(), Some(body));
    assert_eq!(present.revision(), Some(revision(body.as_bytes())));
}

#[test]
fn the_revision_is_the_sha256_python_computes() {
    // hashlib.sha256(b"hello\n").hexdigest()
    assert_eq!(
        revision(b"hello\n"),
        "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
    );
    assert!(is_revision(&revision(b"")));
}

#[test]
fn rejects_files_that_are_not_text_or_too_large() {
    for body in [&b"\xff\xfe"[..], b"nul\0inside"] {
        let error = parse_read(&answer(
            r#"{"state":"present","home":"/home/george"}"#,
            body,
        ))
        .unwrap_err();
        assert!(
            matches!(&error, InstanceError::InstructionsUnsupported { path, reason: "text" } if path == PATH),
            "{error:?}"
        );
    }
    let huge = vec![b'a'; MAX_INSTRUCTIONS_BYTES + 1];
    let error = parse_read(&answer(
        r#"{"state":"present","home":"/home/george"}"#,
        &huge,
    ))
    .unwrap_err();
    assert!(matches!(error, InstanceError::InstructionsTooLarge { .. }));
}

#[test]
fn maps_refusals_to_their_errors() {
    for (reason, expected) in [
        ("folder", Some("folder")),
        ("owner", Some("owner")),
        ("link", Some("link")),
        ("special", Some("special")),
        ("size", None),
    ] {
        let header = format!(r#"{{"state":"refused","home":"{HOME}","reason":"{reason}"}}"#);
        for error in [
            parse_read(&answer(&header, b"")).unwrap_err(),
            parse_write(&answer(&header, b""), String::new()).unwrap_err(),
        ] {
            match (expected, error) {
                (Some(expected), InstanceError::InstructionsUnsupported { path, reason }) => {
                    assert_eq!((path.as_str(), reason), (PATH, expected));
                }
                (None, InstanceError::InstructionsTooLarge { path, limit }) => {
                    assert_eq!((path.as_str(), limit), (PATH, MAX_INSTRUCTIONS_BYTES));
                }
                (_, other) => panic!("{reason}: {other:?}"),
            }
        }
    }
}

#[test]
fn a_save_reports_the_new_revision_or_a_change() {
    let saved = parse_write(
        &answer(r#"{"state":"saved","home":"/home/george"}"#, b""),
        "new".to_owned(),
    )
    .unwrap();
    assert_eq!(saved.content.as_deref(), Some("new"));
    assert_eq!(saved.revision(), Some(revision(b"new")));

    let changed = parse_write(
        &answer(r#"{"state":"changed","home":"/home/george"}"#, b""),
        "new".to_owned(),
    )
    .unwrap_err();
    assert!(matches!(changed, InstanceError::InstructionsChanged { path } if path == PATH));
}

#[test]
fn rejects_answers_that_do_not_fit_the_operation() {
    let unexpected = [
        parse_read(b"").unwrap_err(),
        parse_read(b"{\"state\":\"missing\",\"home\":\"/home/george\"}").unwrap_err(),
        parse_read(&answer(r#"{"state":"saved","home":"/home/george"}"#, b"")).unwrap_err(),
        parse_read(&answer(r#"{"state":"bogus","home":"/home/george"}"#, b"")).unwrap_err(),
        parse_read(&answer(r#"{"state":"missing","home":"relative"}"#, b"")).unwrap_err(),
        parse_read(&answer(r#"{"state":"missing","home":"/home/../etc"}"#, b"")).unwrap_err(),
        parse_read(&answer(
            r#"{"state":"missing","home":"/home/a\u001b"}"#,
            b"",
        ))
        .unwrap_err(),
        parse_write(
            &answer(r#"{"state":"present","home":"/home/george"}"#, b""),
            String::new(),
        )
        .unwrap_err(),
        parse_write(
            &answer(r#"{"state":"saved","home":"/home/george"}"#, b"extra"),
            String::new(),
        )
        .unwrap_err(),
    ];
    for error in unexpected {
        assert!(
            matches!(error, InstanceError::GuestCommand { .. }),
            "{error:?}"
        );
    }
    let long_home = format!(
        r#"{{"state":"missing","home":"/{}"}}"#,
        "a".repeat(MAX_HOME_LEN)
    );
    assert!(parse_read(&answer(&long_home, b"")).is_err());
}

#[test]
fn builds_requests_only_for_valid_content_and_revisions() {
    let input = request("hi", None).unwrap();
    assert_eq!(&input[..], b"{\"expected\":null}\nhi");
    let expected = revision(b"old");
    let input = request("", Some(&expected)).unwrap();
    assert_eq!(
        input,
        format!("{{\"expected\":\"{expected}\"}}\n").into_bytes()
    );

    assert!(request(&"a".repeat(MAX_INSTRUCTIONS_BYTES), None).is_ok());
    assert!(matches!(
        request(&"a".repeat(MAX_INSTRUCTIONS_BYTES + 1), None),
        Err(InstanceError::InstructionsTooLarge { .. })
    ));
    assert!(matches!(
        request("a\0b", None),
        Err(InstanceError::InvalidInstructions(_))
    ));
    for bad in ["", "abc", &"A".repeat(64), &"g".repeat(64), &"a".repeat(65)] {
        assert!(
            matches!(
                request("x", Some(bad)),
                Err(InstanceError::InvalidInstructions(_))
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn the_helper_runs_as_the_user_without_following_links() {
    assert!(!SCRIPT.contains("sudo"));
    assert!(SCRIPT.contains("O_NOFOLLOW"));
    assert!(SCRIPT.contains("os.rename("));
    assert!(SCRIPT.contains(&format!(
        "MAX_BYTES = {} * 1024",
        MAX_INSTRUCTIONS_BYTES / 1024
    )));
    assert!(command("read").starts_with("python3 -I -c '"));
    assert!(command("write").ends_with(" write"));
}

#[test]
fn codex_has_a_file_of_its_own() {
    const AGENTS: &str = "/home/george/.codex/AGENTS.md";
    let of = Provider::Codex;

    let missing = answer(r#"{"state":"missing","home":"/home/george"}"#, b"");
    assert_eq!(super::parse_read(of, &missing).unwrap().path, AGENTS);
    let present = answer(r#"{"state":"present","home":"/home/george"}"#, b"rules");
    let present = super::parse_read(of, &present).unwrap();
    assert_eq!(present.path, AGENTS);
    assert_eq!(present.content.as_deref(), Some("rules"));

    let saved = answer(r#"{"state":"saved","home":"/home/george"}"#, b"");
    let saved = super::parse_write(of, &saved, "new".to_owned()).unwrap();
    assert_eq!(saved.path, AGENTS);
    let changed = answer(r#"{"state":"changed","home":"/home/george"}"#, b"");
    let changed = super::parse_write(of, &changed, "new".to_owned()).unwrap_err();
    assert!(matches!(changed, InstanceError::InstructionsChanged { path } if path == AGENTS));

    let large = super::request(of, &"a".repeat(MAX_INSTRUCTIONS_BYTES + 1), None).unwrap_err();
    assert_eq!(
        large.to_string(),
        "~/.codex/AGENTS.md is larger than 262144 bytes"
    );
}

#[test]
fn the_helper_knows_both_files_by_the_same_names() {
    for of in Provider::ALL {
        let (folder, name) = file(of).split_once('/').unwrap();
        let entry = format!(r#""{of}": ("{folder}", "{name}")"#);
        assert!(SCRIPT.contains(&entry), "{entry}");
        assert!(super::command(of, "read").ends_with(&format!(" {of} read")));
    }
}
