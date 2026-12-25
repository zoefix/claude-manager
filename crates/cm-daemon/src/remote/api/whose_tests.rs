use std::sync::Mutex;

use cm_chat_proto::{ChatListChanged, ChatListEntry, ConversationState, Provider as Named};
use cm_remote::api::{AccountCodex, ComputerPlatform, ComputerSummary};

use super::*;
use crate::remote::testing::accounts::summary;
use crate::remote::testing::chats::{FakeMachine, entry};
use crate::remote::testing::machine::work;

fn id(byte: u8) -> InstanceId {
    InstanceId::from(uuid::Uuid::from_bytes([byte; 16]))
}

/// One with Claude alone, one with both and one with Codex alone.
fn accounts() -> [Account; 3] {
    let both = Account {
        id: id(2),
        name: "Both".to_owned(),
        codex: Some(CodexStanding::Ready),
        ..work()
    };
    let codex = Account {
        id: id(3),
        name: "Codex".to_owned(),
        has_claude: false,
        ..both.clone()
    };
    [work(), both, codex]
}

fn ears(features: &[PhoneFeature]) -> Ears {
    let machine = FakeMachine::default();
    machine.have(accounts().to_vec());
    let given = Granted::new(&[], &[], features, features);
    Ears::new(Arc::new(machine), Arc::new(Mutex::new(given)))
}

/// `account` as before there was Codex.
fn as_before(account: &Account) -> Account {
    Account {
        codex: None,
        ..account.clone()
    }
}

#[test]
fn an_older_phone_knows_accounts_by_their_claude() {
    let [claude, both, codex] = accounts();
    let older = ears(&[]);
    assert_eq!(older.check(claude.id), Ok(()));
    assert_eq!(older.check(both.id), Ok(()));
    assert_eq!(older.check(codex.id), Err(no_account()));
    assert_eq!(older.check(id(9)), Ok(()), "one nobody read yet");
    assert_eq!(older.account(both.clone()), Some(as_before(&both)));
    assert_eq!(older.account(codex), None);

    let newer = ears(&[PhoneFeature::Codex]);
    for account in accounts() {
        assert_eq!(newer.check(account.id), Ok(()));
        assert_eq!(newer.account(account.clone()), Some(account));
    }
}

#[test]
fn an_overview_and_what_is_asked_of_one_account_leave_out_what_a_phone_does_not_hear_of() {
    let of = |id, has_claude| AccountSummary {
        id,
        has_claude,
        codex: Some(AccountCodex::default()),
        ..summary()
    };
    let overview = AccountsOverview {
        computer: ComputerSummary {
            name: "Studio".to_owned(),
            platform: ComputerPlatform::Mac,
            app_version: "0.1.72".to_owned(),
            is_keeping_awake: false,
        },
        accounts: vec![summary(), of(id(2), true), of(id(3), false)],
    };
    let told = AccountSummary {
        id: id(2),
        ..summary()
    };
    let (older, newer) = (ears(&[]), ears(&[PhoneFeature::Codex]));
    assert_eq!(
        older.overview(overview.clone()).accounts,
        [summary(), told.clone()]
    );
    assert_eq!(newer.overview(overview.clone()), overview);

    let detail = |id, has_claude| AccountDetail {
        account: Box::new(of(id, has_claude)),
        resources: None,
        sign_ins: Vec::new(),
    };
    let stopping = |id, has_claude| AccountStop::Stopping {
        account: Box::new(of(id, has_claude)),
    };
    let heard = older
        .detail(detail(id(2), true))
        .map(|detail| *detail.account);
    assert_eq!(heard, Ok(told));
    assert_eq!(older.detail(detail(id(3), false)), Err(no_account()));
    assert_eq!(older.stop(stopping(id(3), false)), Err(no_account()));
    assert_eq!(
        newer.stop(stopping(id(3), false)),
        Ok(stopping(id(3), false))
    );
}

fn listed(account: &Account) -> ChatListEntry {
    let mut listed = entry(ConversationState::Idle, false);
    listed.chat.instance = account.id;
    listed
}

#[test]
fn a_page_of_conversations_is_of_the_accounts_a_phone_hears_of() {
    let page = || ChatListPage {
        live: accounts().iter().map(listed).collect(),
        recent: accounts().iter().rev().map(listed).collect(),
        cursor: Some("c".to_owned()),
    };
    let of = |entries: &[ChatListEntry]| -> Vec<InstanceId> {
        entries.iter().map(|entry| entry.chat.instance).collect()
    };
    let [claude, both, _] = accounts();
    let mut told = page();
    ears(&[]).chats(&mut told);
    assert_eq!(of(&told.live), [claude.id, both.id]);
    assert_eq!(of(&told.recent), [both.id, claude.id]);
    assert_eq!(told.cursor, page().cursor);

    let mut told = page();
    ears(&[PhoneFeature::Codex]).chats(&mut told);
    assert_eq!(told, page());
}

fn changed(account: &Account) -> ComputerEvent {
    ComputerEvent::AccountChanged {
        account: account.clone(),
    }
}

fn removed(account: &Account) -> ComputerEvent {
    ComputerEvent::AccountRemoved {
        account: account.id,
    }
}

#[test]
fn an_account_goes_and_comes_with_its_claude_for_an_older_phone() {
    let [_, both, codex] = accounts();
    let mut hearing = Hearing::new(ears(&[]));
    assert_eq!(hearing.hears(changed(&codex)), None, "never heard of");
    assert_eq!(hearing.hears(removed(&codex)), None);

    let told = changed(&as_before(&both));
    assert_eq!(hearing.hears(changed(&both)), Some(told.clone()));
    let without = Account {
        has_claude: false,
        ..both.clone()
    };
    assert_eq!(hearing.hears(changed(&without)), Some(removed(&both)));
    assert_eq!(hearing.hears(changed(&without)), None, "gone already");
    assert_eq!(hearing.hears(changed(&both)), Some(told));
    assert_eq!(hearing.hears(removed(&both)), Some(removed(&both)));
}

#[test]
fn a_phone_that_knows_codex_hears_everything_as_it_happens() {
    let [_, _, codex] = accounts();
    let mut hearing = Hearing::new(ears(&[PhoneFeature::Codex]));
    let said = ComputerEvent::ChatListChanged(ChatListChanged {
        entry: listed(&codex),
    });
    for event in [changed(&codex), said.clone(), removed(&codex)] {
        assert_eq!(hearing.hears(event.clone()), Some(event));
    }
    assert_eq!(Hearing::new(ears(&[])).hears(said), None);
}

#[test]
fn a_new_conversation_is_with_whom_it_names_else_with_claude_where_there_is_one() {
    let [claude, both, codex] = accounts();
    for (account, asked, with) in [
        (Some(&claude), None, Provider::Claude),
        (Some(&both), None, Provider::Claude),
        (Some(&codex), None, Provider::Codex),
        (None, None, Provider::Claude),
        (Some(&both), Some(Named::Codex), Provider::Codex),
        (Some(&codex), Some(Named::Claude), Provider::Claude),
    ] {
        assert_eq!(settle(account, asked), with, "{account:?} {asked:?}");
    }
}

#[test]
fn a_new_conversation_that_would_only_end_with_why_does_not_begin() {
    let [claude, both, codex] = accounts();
    let refused = |problem| Err(blocked(both.id, problem));
    assert_eq!(
        check_can_begin(Some(&codex), Provider::Claude),
        Err(ApiError::Invalid {
            field: "provider".to_owned()
        })
    );
    assert_eq!(
        check_can_begin(Some(&claude), Provider::Codex),
        Err(blocked(claude.id, CodexProblem::NotInstalled))
    );
    assert_eq!(check_can_begin(None, Provider::Codex), Ok(()));
    for (standing, begins) in [
        (CodexStanding::Ready, Ok(())),
        (CodexStanding::SettingUp, Ok(())),
        (CodexStanding::Unread, Ok(())),
        (CodexStanding::Unknown, Ok(())),
        (CodexStanding::Failed, refused(CodexProblem::NotInstalled)),
        (CodexStanding::SignedOut, refused(CodexProblem::SignedOut)),
        (
            CodexStanding::SignInEnded,
            refused(CodexProblem::SignInEnded),
        ),
    ] {
        let account = Account {
            codex: Some(standing),
            ..both.clone()
        };
        let can_begin = |provider| check_can_begin(Some(&account), provider);
        assert_eq!(can_begin(Provider::Codex), begins, "{standing:?}");
        assert_eq!(can_begin(Provider::Claude), Ok(()), "{standing:?}");
        let stopped = Account {
            state: AccountState::Stopped,
            ..account
        };
        let started_first = check_can_begin(Some(&stopped), Provider::Codex);
        assert_eq!(started_first, Ok(()), "{standing:?}");
    }
}
