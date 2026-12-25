use cm_proto::{ApiError, ErrorCode};

use super::*;

fn agents(own: Provider, codex: Option<SubSessionRefusal>) -> Agents {
    let agent = |provider, problem| Agent {
        provider,
        problem,
        resets_at: None,
    };
    Agents {
        own,
        all: vec![agent(Provider::Claude, None), agent(Provider::Codex, codex)],
    }
}

fn status(setup: CodexSetup, sign_in: CodexSignIn) -> CodexStatus {
    CodexStatus {
        setup,
        version: None,
        sign_in,
        signing_in: None,
    }
}

#[test]
fn an_account_with_one_agent_alone_says_nothing_of_it() {
    for provider in Provider::ALL {
        let alone = Agents {
            own: provider,
            all: vec![Agent {
                provider,
                problem: Some(SubSessionRefusal::SignedOut),
                resets_at: None,
            }],
        };
        assert!(!alone.is_choice());
        assert_eq!(alone.standing(), None);
        assert_eq!(alone.about(), None);
        assert!(alone.command().is_none());
    }
}

#[test]
fn the_tool_says_whom_a_sub_session_can_be_with_and_whose_this_conversation_is() {
    assert_eq!(
        agents(Provider::Claude, None).about().as_deref(),
        Some(
            "This account has Claude and Codex. A sub-session is with Claude, as this \
             conversation is, unless agent names another; one with another starts on that \
             agent's own default model, and has its own tools and memory. Your words to it are \
             not the person's: what needs their approval there, they give there. When it is to \
             change files, start it with worktree: true, so that the two of you never change the \
             same files at once."
        )
    );
    let from_codex = agents(Provider::Codex, None).about().expect("a choice");
    assert!(
        from_codex.contains("is with Codex, as this conversation is"),
        "{from_codex}"
    );
    // The model reads a description's first 4096 characters, the tool's own words included.
    assert!(from_codex.chars().count() < 1500);
}

#[test]
fn one_that_is_not_signed_in_is_said_so_with_who_can_change_it() {
    let signed_out = agents(Provider::Claude, Some(SubSessionRefusal::SignedOut));
    let words = "This account has Claude and Codex. Codex is not signed in in this account, so no \
                 sub-session can be with it until the person signs in to it in Claude Manager.";
    assert_eq!(signed_out.standing().as_deref(), Some(words));
    // The words of a tool may be older than how it stands: they say where to look.
    let about = signed_out.about().expect("a choice");
    assert!(
        about.starts_with(&format!("{words} list_sessions says how each stands now. ")),
        "{about}"
    );
    let Some(BridgeCommand::SessionAgents { agents, about }) = signed_out.command() else {
        panic!("a choice is told to the plugin")
    };
    assert_eq!(agents, ["claude", "codex"]);
    assert_eq!(Some(about), signed_out.about());
}

#[test]
fn whatever_stands_in_the_way_of_an_agent_is_said_with_its_name_within_what_a_plugin_passes_on() {
    let at = "2026-12-26T00:00:00Z".parse().ok();
    for provider in Provider::ALL {
        for problem in [
            SubSessionRefusal::ProviderMissing,
            SubSessionRefusal::NotInstalled,
            SubSessionRefusal::SignedOut,
            SubSessionRefusal::ServerFailed,
            SubSessionRefusal::NoWorktree,
            SubSessionRefusal::NearLimit,
        ] {
            for resets_at in [None, at] {
                let words = problem_words(provider, problem, resets_at).expect("words");
                assert!(words.contains(provider.name()), "{words}");
                // The plugin passes on at most 300 characters.
                assert!(words.chars().count() <= 300, "{words}");
            }
        }
        let until = problem_words(provider, SubSessionRefusal::NearLimit, at).expect("words");
        assert!(until.contains("at 2026-12-26T00:00:00Z."), "{until}");
        assert_eq!(
            problem_words(provider, SubSessionRefusal::Folder, None),
            None
        );
    }
}

#[test]
fn one_near_its_own_limits_is_told_when_to_go_on_within_what_a_plugin_passes_on() {
    let at = "2026-12-26T00:00:00Z".parse().ok();
    for provider in Provider::ALL {
        for (resets_at, until) in [
            (None, "limits in this account. The message was not sent."),
            (
                at,
                "room again at 2026-12-26T00:00:00Z. The message was not sent.",
            ),
        ] {
            let words = own_limit_words(provider, NearLimit { resets_at });
            assert!(words.starts_with(provider.name()), "{words}");
            assert!(words.contains(until), "{words}");
            assert!(words.chars().count() <= 300, "{words}");
        }
    }
}

#[test]
fn a_codex_that_is_not_set_up_or_not_signed_in_takes_none_and_one_not_read_yet_may() {
    let signed_in = || CodexSignIn::SignedIn {
        email: None,
        plan: None,
        is_key: true,
    };
    for setup in [
        CodexSetup::Waiting,
        CodexSetup::Installing { percent: Some(40) },
        CodexSetup::Failed {
            error: ApiError::new(ErrorCode::CodexNotInstalled, "no room"),
        },
    ] {
        assert_eq!(
            codex_problem(&status(setup, signed_in())),
            Some(SubSessionRefusal::NotInstalled)
        );
    }
    for sign_in in [CodexSignIn::SignedOut, CodexSignIn::Ended { email: None }] {
        assert_eq!(
            codex_problem(&status(CodexSetup::Ready, sign_in)),
            Some(SubSessionRefusal::SignedOut)
        );
    }
    for sign_in in [signed_in(), CodexSignIn::Unread, CodexSignIn::Unknown] {
        assert_eq!(codex_problem(&status(CodexSetup::Ready, sign_in)), None);
    }
}

#[test]
fn an_agent_has_room_again_after_the_last_of_its_windows_or_nobody_knows_when() {
    let at = |text: &str| text.parse::<Timestamp>().ok();
    let (soon, late) = (at("2026-12-24T09:00:00Z"), at("2026-12-26T00:00:00Z"));
    let until = |resets_at| Some(NearLimit { resets_at });
    assert_eq!(NearLimit::of(Vec::new()), None);
    assert_eq!(NearLimit::of(vec![late, soon]), until(late));
    assert_eq!(NearLimit::of(vec![soon, None]), until(None));
}

#[test]
fn names_are_listed_as_a_sentence_has_them() {
    assert_eq!(listed(&[], "and"), "");
    assert_eq!(listed(&["Claude"], "and"), "Claude");
    assert_eq!(listed(&["Claude", "Codex"], "and"), "Claude and Codex");
    assert_eq!(listed(&["a", "b", "c"], "or"), "a, b or c");
}
