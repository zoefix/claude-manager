use cm_conversations::Folder;
use cm_model::Provider;

use super::*;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const FOURTH: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn found(session: &str, cwd: &str, seconds: i64, is_library: bool) -> Found {
    Found {
        session: session.into(),
        cwd: cwd.into(),
        updated_at: at(seconds),
        created_at: None,
        title: None,
        is_title_custom: false,
        prompt: Some(format!("about {cwd}")),
        is_paste_only: false,
        is_headless: false,
        is_library,
        provider: Provider::Claude,
    }
}

fn project(path: &str, seconds: i64, conversations: u32, is_linux_only: bool) -> IndexedProject {
    IndexedProject {
        path: path.into(),
        is_linux_only,
        updated_at: at(seconds),
        conversations,
    }
}

struct Given {
    instance: InstanceId,
    rules: Rules,
    links: Vec<ConversationLinkRecord>,
    order: Vec<String>,
    open: HashSet<String>,
    started: HashMap<String, InstanceId>,
}

impl Given {
    fn new(rules: Rules) -> Self {
        Self {
            instance: InstanceId::generate(),
            rules,
            links: Vec::new(),
            order: Vec::new(),
            open: HashSet::new(),
            started: HashMap::new(),
        }
    }

    fn assemble(&self, found: Vec<Found>) -> ConversationIndex {
        assemble(Parts {
            instance: self.instance,
            source: ConversationIndexSource::Live,
            found,
            rules: &self.rules,
            links: &self.links,
            order: &self.order,
            open: &self.open,
            started: &self.started,
            is_partial: false,
            read_at: at(1000),
        })
    }
}

#[test]
fn conversations_are_grouped_by_the_folder_they_started_in() {
    let given = Given::new(Rules::new(vec![Folder::new(
        "/Users/me/app",
        "/Users/me/app",
    )]));
    let index = given.assemble(vec![
        found(FIRST, "/Users/me/app", 100, true),
        found(
            SECOND,
            "/Users/me/app/.claude/worktrees/fix-login",
            300,
            true,
        ),
        found(THIRD, "/home/zoe/notes", 200, false),
        found(FOURTH, "/Users/me/app/docs", 50, false),
    ]);
    let order: Vec<&str> = index
        .conversations
        .iter()
        .map(|conversation| conversation.session.as_str())
        .collect();
    assert_eq!(order, [SECOND, THIRD, FIRST, FOURTH], "newest first");
    let worktree = &index.conversations[0];
    assert_eq!(worktree.project, "/Users/me/app");
    assert_eq!(worktree.worktree.as_deref(), Some("fix-login"));
    assert_eq!(worktree.cwd, "/Users/me/app/.claude/worktrees/fix-login");
    assert_eq!(
        index.projects,
        [
            project("/Users/me/app", 300, 2, false),
            project("/home/zoe/notes", 200, 1, true),
            project("/Users/me/app/docs", 50, 1, false),
        ]
    );
    assert!(!index.is_arranged);
    assert!(!index.is_partial);
    assert_eq!(index.instance, given.instance);
}

#[test]
fn conversations_with_either_are_one_list() {
    let app = Folder::new("/Users/me/app", "/Users/me/app");
    let given = Given::new(Rules::new(vec![app]));
    let with_codex = |session, cwd, seconds| Found {
        provider: Provider::Codex,
        ..found(session, cwd, seconds, false)
    };
    let index = given.assemble(vec![
        found(FIRST, "/Users/me/app", 100, true),
        with_codex(SECOND, "/Users/me/app/.claude/worktrees/fix-login", 300),
        found(THIRD, "/Users/me/app", 200, true),
        with_codex(FOURTH, "/home/zoe/notes", 50),
    ]);
    let listed: Vec<_> = index
        .conversations
        .iter()
        .map(|listed| (listed.session.as_str(), listed.provider))
        .collect();
    assert_eq!(
        listed,
        [
            (SECOND, Provider::Codex),
            (THIRD, Provider::Claude),
            (FIRST, Provider::Claude),
            (FOURTH, Provider::Codex),
        ]
    );
    let in_worktree = &index.conversations[0];
    assert_eq!(in_worktree.project, "/Users/me/app");
    assert_eq!(in_worktree.worktree.as_deref(), Some("fix-login"));
    assert_eq!(in_worktree.origin, None, "nobody else's Codex has it");
    assert_eq!(
        index.projects,
        [
            project("/Users/me/app", 300, 3, false),
            project("/home/zoe/notes", 50, 1, true),
        ]
    );
}

/// Codex names a folder as Linux does.
#[test]
fn one_with_codex_is_listed_under_this_computers_name_of_its_folder() {
    let app = Folder::new("/mnt/cm-host/c/Users/me/app", r"C:\Users\me\app");
    let given = Given::new(Rules::new(vec![app]));
    let with_codex = |session, cwd, seconds| Found {
        provider: Provider::Codex,
        ..found(session, cwd, seconds, false)
    };
    let index = given.assemble(vec![
        with_codex(FIRST, "/mnt/cm-host/c/Users/me/app/src", 200),
        with_codex(
            SECOND,
            "/mnt/cm-host/c/Users/me/app/.claude/worktrees/login",
            100,
        ),
    ]);
    let [first, second] = &index.conversations[..] else {
        panic!("{:?}", index.conversations);
    };
    assert_eq!(first.cwd, r"C:\Users\me\app\src");
    assert_eq!(first.project, r"C:\Users\me\app\src");
    assert_eq!(second.cwd, r"C:\Users\me\app\.claude\worktrees\login");
    assert_eq!(second.project, r"C:\Users\me\app");
    assert_eq!(second.worktree.as_deref(), Some("login"));
    assert!(index.projects.iter().all(|project| !project.is_linux_only));
}

#[test]
fn a_conversation_that_ran_headless_says_so() {
    let given = Given::new(Rules::default());
    let headless = Found {
        is_headless: true,
        ..found(FIRST, "/a", 200, false)
    };
    let index = given.assemble(vec![headless, found(SECOND, "/a", 100, false)]);
    let flags: Vec<(&str, bool)> = index
        .conversations
        .iter()
        .map(|conversation| (conversation.session.as_str(), conversation.is_headless))
        .collect();
    assert_eq!(flags, [(FIRST, true), (SECOND, false)]);
}

#[test]
fn folders_the_person_placed_follow_the_new_ones_in_their_order() {
    let mut given = Given::new(Rules::default());
    given.order = vec!["/c".into(), "/gone".into(), "/a".into()];
    let index = given.assemble(vec![
        found(FIRST, "/a", 400, false),
        found(SECOND, "/b", 100, false),
        found(THIRD, "/c", 300, false),
        found(FOURTH, "/d", 200, false),
    ]);
    let paths: Vec<&str> = index
        .projects
        .iter()
        .map(|project| project.path.as_str())
        .collect();
    assert_eq!(paths, ["/d", "/b", "/c", "/a"]);
    assert!(index.is_arranged);
}

#[test]
fn links_origins_and_open_ones_are_told() {
    let mut given = Given::new(Rules::new(vec![Folder::new(
        "/Users/me/app",
        "/Users/me/app",
    )]));
    let other = InstanceId::generate();
    given.started.insert(FIRST.into(), other);
    given.started.insert(SECOND.into(), given.instance);
    given.open.insert(THIRD.into());
    given.links.push(ConversationLinkRecord {
        session: THIRD.into(),
        parent: FIRST.into(),
        title: Some("Review".into()),
        linked_at: at(1),
    });
    let index = given.assemble(vec![
        found(FIRST, "/Users/me/app", 400, true),
        found(SECOND, "/Users/me/app", 300, true),
        found(THIRD, "/Users/me/app", 200, true),
        found(FOURTH, "/home/zoe/x", 100, false),
    ]);
    let by_session = |session: &str| {
        index
            .conversations
            .iter()
            .find(|conversation| conversation.session == session)
            .unwrap()
            .clone()
    };
    assert_eq!(
        by_session(FIRST).origin,
        Some(ConversationStart::Account { instance: other })
    );
    assert_eq!(by_session(SECOND).origin, None, "this account started it");
    assert_eq!(by_session(THIRD).origin, Some(ConversationStart::Computer));
    assert_eq!(by_session(FOURTH).origin, None, "the account's own");
    let linked = by_session(THIRD);
    assert!(linked.is_open);
    assert_eq!(linked.parent.as_deref(), Some(FIRST));
    assert_eq!(linked.given_title.as_deref(), Some("Review"));
    assert!(!by_session(FIRST).is_open);
}

#[test]
fn a_linux_conversation_is_listed_by_this_computer_s_path() {
    let given = Given::new(Rules::new(vec![Folder::new(
        "/mnt/cm-host/c/Users/me/app",
        r"C:\Users\me\app",
    )]));
    let index = given.assemble(vec![found(
        FIRST,
        "/mnt/cm-host/c/Users/me/app/.claude/worktrees/x/src",
        1,
        false,
    )]);
    let conversation = &index.conversations[0];
    assert_eq!(conversation.project, r"C:\Users\me\app");
    assert_eq!(conversation.worktree.as_deref(), Some("x"));
    assert_eq!(index.projects, [project(r"C:\Users\me\app", 1, 1, false)]);
}

#[test]
fn past_the_limit_the_newest_are_kept() {
    let given = Given::new(Rules::default());
    let found: Vec<Found> = (0..=MAX_INDEXED_CONVERSATIONS)
        .map(|index| {
            let session = format!("00000000-0000-4000-8000-{index:012}");
            let seconds = i64::try_from(index).unwrap();
            self::found(&session, "/a", seconds, false)
        })
        .collect();
    let index = given.assemble(found);
    assert!(index.is_partial);
    assert_eq!(index.conversations.len(), MAX_INDEXED_CONVERSATIONS);
    assert_eq!(
        index.conversations.last().unwrap().updated_at,
        at(1),
        "the oldest went"
    );
    assert_eq!(
        index.projects[0].conversations,
        u32::try_from(MAX_INDEXED_CONVERSATIONS).unwrap()
    );
}
