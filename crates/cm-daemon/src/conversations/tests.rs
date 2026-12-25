use cm_store::Store;

use super::*;

fn account(store: &mut Store) -> cm_model::Instance {
    store
        .create_instance(cm_store::NewInstanceRecord {
            id: cm_model::InstanceId::generate(),
            name: cm_model::InstanceName::parse("Before").unwrap(),
            color: None,
            proxy_id: None,
            environment: cm_model::Environment {
                timezone: cm_model::Timezone::utc(),
                locale: cm_model::Locale::parse(cm_model::Locale::DEFAULT).unwrap(),
            },
            resources: cm_model::Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: jiff::Timestamp::UNIX_EPOCH,
        })
        .unwrap()
}

#[test]
fn existing_accounts_are_switched_on_once() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(&directory.path().join("state.db")).unwrap();
    let before = account(&mut store);

    upgrade(&mut store).unwrap();
    assert!(
        store
            .instance(before.id)
            .unwrap()
            .unwrap()
            .sync_host_sessions
    );
    assert!(store.load_preferences().unwrap().conversation_sync_upgraded);

    let mut chosen = store.instance(before.id).unwrap().unwrap();
    chosen.sync_host_sessions = false;
    store.update_instance(&chosen).unwrap();
    upgrade(&mut store).unwrap();
    assert!(
        !store
            .instance(before.id)
            .unwrap()
            .unwrap()
            .sync_host_sessions,
        "a choice made after the upgrade stays"
    );
}

const SESSION: &str = "0b4d5f6e-1111-4222-8333-944455556666";

#[test]
fn origin_logs_skip_damaged_and_cut_lines() {
    let directory = tempfile::tempdir().unwrap();
    let log = directory.path().join("conversation-origins.jsonl");
    let origin = cm_conversations::Origin {
        session: SESSION.into(),
        project: "-p".into(),
        account: "a".into(),
        at: 1,
    };
    let foreign = cm_conversations::Origin {
        session: "../escape".into(),
        ..origin.clone()
    };
    std::fs::write(
        &log,
        format!(
            "not json\n{}{}{{\"session\":",
            origin.line(),
            foreign.line()
        ),
    )
    .unwrap();
    assert_eq!(read_origins(&log), [origin]);
    assert!(read_origins(&directory.path().join("missing")).is_empty());
}

#[test]
fn registrations_are_read_from_their_folder() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(directory.path().join(name), text).unwrap();
    write(
        "100.json",
        &format!(r#"{{"pid":100,"sessionId":"{SESSION}","status":"busy"}}"#),
    );
    write("200.json", "{}");
    write("100.abc.key", "secret");
    let found = registrations(directory.path()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].pid, found[0].busy), (100, true));
    assert!(
        registrations(&directory.path().join("missing"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn this_computers_claude_code_is_looked_for_in_the_daemons_home_alone() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let sessions = home.path().join(".claude").join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join("1.json"),
        format!(
            r#"{{"pid":{},"sessionId":"{SESSION}","status":"idle"}}"#,
            std::process::id()
        ),
    )
    .unwrap();
    assert_eq!(open_here(home.path(), SESSION).unwrap(), [false]);
    assert!(
        open_here(elsewhere.path(), SESSION).unwrap().is_empty(),
        "no other home is read, the person's own among them"
    );
    assert_eq!(
        sessions_open_here(home.path()).unwrap(),
        HashSet::from([SESSION.to_ascii_lowercase()]),
        "the list finds what a delete finds"
    );
    assert!(sessions_open_here(elsewhere.path()).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn registrations_that_cannot_be_read_are_an_error_not_none() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let unreadable = directory.path().join("100.json");
    std::fs::write(
        &unreadable,
        format!(r#"{{"pid":100,"sessionId":"{SESSION}","status":"busy"}}"#),
    )
    .unwrap();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(registrations(directory.path()).is_err());
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o600)).unwrap();
    for n in 0..=MAX_REGISTRATIONS {
        std::fs::write(directory.path().join(format!("{n}x.json")), "{}").unwrap();
    }
    assert!(
        registrations(directory.path()).is_err(),
        "more than are looked at cannot be told apart"
    );
}

#[test]
fn only_the_person_hears_that_a_place_could_not_say() {
    let unsure = || Some(delete::unsure("account", None));
    let open = vec![OpenConversation {
        instance: None,
        busy: true,
        desktop: false,
    }];
    let refused = told(Vec::new(), unsure(), true).unwrap_err();
    assert_eq!(refused.param("place"), Some("account"));
    assert_eq!(
        told(open.clone(), unsure(), true).unwrap(),
        open,
        "one place that has it is enough to ask about"
    );
    assert!(told(Vec::new(), None, true).unwrap().is_empty());
    assert!(
        told(Vec::new(), unsure(), false).unwrap().is_empty(),
        "a plugin gets what is known, as always"
    );
}

#[test]
fn a_new_install_is_not_told_about_a_change() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(&directory.path().join("state.db")).unwrap();
    upgrade(&mut store).unwrap();
    assert!(
        store
            .load_preferences()
            .unwrap()
            .conversation_sync_introduced
    );

    let directory = tempfile::tempdir().unwrap();
    let mut store = Store::open(&directory.path().join("state.db")).unwrap();
    account(&mut store);
    upgrade(&mut store).unwrap();
    assert!(
        !store
            .load_preferences()
            .unwrap()
            .conversation_sync_introduced
    );
}
