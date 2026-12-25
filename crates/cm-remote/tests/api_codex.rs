//! What a phone given `codex` reads and may ask of OpenAI's Codex, pinned to JSON, and that one
//! without it is told the accounts as before and refused by name.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::Instant;

use api_support::{
    AT, FakeComputer, INSTANCE, account, chat, chat_json, from_json, instance, pins, summary,
};
use cm_chat_proto::{Capability, CodexBlock, CodexProblem, Provider};
use cm_remote::api::{
    Account, AccountCodex, AccountIdentity, AccountOptionsQuery, AccountQuota, AccountSummary,
    AddCrewMember, ApiError, ApiRequest, CODEX_FIVE_HOUR, CODEX_OTHER, CODEX_WEEKLY,
    CODEX_WORKSPACE, ChangeChatSetting, ChatSettingAction, CodexStanding, CreateCrewProject,
    CrewQuotaSource, CrewWorkerKind, CrewWorkerRef, Dispatcher, EndCrewRest, Granted, Method,
    PanelModes, PanelTier, PhoneCapabilities, PhoneFeature, QuotaSpan, QuotaState, QuotaWindow,
    RateLimits, StartConversation,
};
use cm_remote::{ErrorCode, RemoteError, Request, RequestId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use zeroize::Zeroizing;

fn with_codex() -> Granted {
    Granted::new(&[], &[], &[PhoneFeature::Codex], &[PhoneFeature::Codex])
}

fn codex() -> AccountCodex {
    AccountCodex {
        standing: CodexStanding::Ready,
        identity: Some(AccountIdentity {
            masked: "w•••@example.com".to_owned(),
        }),
        plan: Some("plus".to_owned()),
        is_key: false,
        quota: AccountQuota {
            state: QuotaState::NearlyFull,
            windows: vec![QuotaWindow {
                kind: CODEX_FIVE_HOUR.to_owned(),
                span: QuotaSpan::of_kind(CODEX_FIVE_HOUR),
                model: None,
                used_percent: Some(91),
                resets_at: None,
                is_limited: false,
                observed_at: AT.parse().unwrap(),
            }],
            window: Some(CODEX_FIVE_HOUR.to_owned()),
            until: None,
        },
    }
}

#[test]
fn the_feature_goes_by_its_name_and_brings_no_other() {
    pins(&PhoneFeature::Codex, json!("codex"));
    assert!(PhoneFeature::ALL.contains(&PhoneFeature::Codex));
    assert_eq!(with_codex().features(), [PhoneFeature::Codex]);
    let all: Vec<PhoneFeature> = PhoneFeature::ALL
        .iter()
        .copied()
        .filter(|feature| *feature != PhoneFeature::Codex)
        .collect();
    let without = Granted::new(&[], &[], &all, PhoneFeature::ALL);
    assert_eq!(without.features(), all, "nor does any other bring it");
}

#[test]
fn an_account_says_whom_it_has_and_how_its_codex_stands() {
    let mut both = serde_json::to_value(account()).unwrap();
    both["codex"] = json!("signInEnded");
    pins(
        &Account {
            codex: Some(CodexStanding::SignInEnded),
            ..account()
        },
        both.clone(),
    );
    let mut alone = both;
    alone["hasClaude"] = json!(false);
    pins(
        &Account {
            has_claude: false,
            codex: Some(CodexStanding::SignInEnded),
            ..account()
        },
        alone.clone(),
    );
    alone["codex"] = json!("hibernating");
    let newer: Account = from_json(alone);
    assert_eq!(newer.codex, Some(CodexStanding::Unknown));
    for (standing, written) in [
        (CodexStanding::SettingUp, "settingUp"),
        (CodexStanding::Ready, "ready"),
        (CodexStanding::Unread, "unread"),
        (CodexStanding::SignedOut, "signedOut"),
        (CodexStanding::Failed, "failed"),
    ] {
        pins(&standing, json!(written));
    }
}

#[test]
fn an_overview_keeps_codex_apart_from_claude() {
    let mut written = serde_json::to_value(summary()).unwrap();
    written["codex"] = json!({
        "standing": "ready",
        "identity": { "masked": "w•••@example.com" },
        "plan": "plus",
        "quota": {
            "state": "nearlyFull",
            "windows": [{
                "kind": "codex_five_hour", "span": "fiveHour", "usedPercent": 91,
                "isLimited": false, "observedAt": AT,
            }],
            "window": "codex_five_hour",
        },
    });
    let both = AccountSummary {
        codex: Some(codex()),
        ..summary()
    };
    pins(&both, written);
    let key = AccountCodex {
        standing: CodexStanding::Ready,
        is_key: true,
        ..AccountCodex::default()
    };
    pins(
        &key,
        json!({ "standing": "ready", "isKey": true, "quota": { "state": "unknown", "windows": [] } }),
    );
    let bare: AccountCodex = from_json(json!({ "standing": 7, "badge": "x" }));
    assert_eq!(bare, AccountCodex::default());
}

#[test]
fn the_windows_of_codex_have_spans_of_their_own() {
    for (kind, span) in [
        (CODEX_FIVE_HOUR, QuotaSpan::FiveHour),
        (CODEX_WEEKLY, QuotaSpan::Weekly),
        (CODEX_OTHER, QuotaSpan::Unknown),
        (CODEX_WORKSPACE, QuotaSpan::Unknown),
        ("codex_monthly", QuotaSpan::Unknown),
        ("five_hour", QuotaSpan::FiveHour),
        ("seven_day_opus", QuotaSpan::Weekly),
    ] {
        assert_eq!(QuotaSpan::of_kind(kind), span, "{kind}");
    }
    for kind in [CODEX_FIVE_HOUR, CODEX_WEEKLY, CODEX_OTHER, CODEX_WORKSPACE] {
        assert!(cm_remote::api::is_quota_kind(kind), "{kind}");
    }
}

/// A phone without `codex` reads an account with both as it did, and none that has Codex alone.
#[test]
fn a_phone_without_it_is_told_the_accounts_as_before() {
    let both = AccountSummary {
        codex: Some(codex()),
        ..summary()
    };
    assert_eq!(both.clone().without_codex(), Some(summary()));
    let alone = AccountSummary {
        has_claude: false,
        ..both
    };
    assert_eq!(alone.without_codex(), None);
}

fn refused(method: Method, body: &Value, granted: &Granted) -> Option<ApiError> {
    ApiRequest::decode_granted(method, body.to_string().as_bytes(), granted)
        .err()
        .map(|error| error.to_api_error())
}

fn crew_member(worker: &Value) -> Value {
    json!({ "name": "後端", "worker": worker, "isLead": false, "seats": 1 })
}

/// Every request that can name Codex, as it does.
fn that_name_codex() -> Vec<(Method, Value)> {
    let worker = json!({ "codex": INSTANCE });
    let start = json!({ "account": INSTANCE, "key": "k-1", "text": "hi", "provider": "codex" });
    let with = |mut body: Value, field: &str, value: Value| {
        body[field] = value;
        body
    };
    vec![
        (
            Method::AccountOptions,
            json!({ "account": INSTANCE, "provider": "codex" }),
        ),
        (
            Method::StartChat,
            with(start.clone(), "folder", json!("f1")),
        ),
        (
            Method::StartInProject,
            with(start, "project", json!("j0123456789abcdef01234567")),
        ),
        (
            Method::ChatSetting,
            json!({ "chat": chat_json(), "key": "k-2", "action": { "kind": "tier", "tier": "fast" } }),
        ),
        (Method::CrewChoices, json!({ "worker": worker })),
        (Method::EndCrewRest, json!({ "worker": worker })),
        (
            Method::AddCrewMember,
            json!({ "key": "k-3", "project": "g1a2b3", "member": crew_member(&worker) }),
        ),
        (
            Method::UpdateCrewMember,
            json!({ "project": "g1a2b3", "id": "m1a2b3", "member": crew_member(&worker) }),
        ),
        (
            Method::ApplyCrewLineup,
            json!({ "lineup": "l1a2b3", "members": [
                crew_member(&json!({ "agent": "a7k2" })), crew_member(&worker),
            ] }),
        ),
        (
            Method::CreateCrewProject,
            json!({
                "key": "k-4", "folders": ["f1"], "lead": INSTANCE, "leadProvider": "codex",
            }),
        ),
    ]
}

#[test]
fn what_names_codex_is_read_only_from_a_phone_given_it() {
    for (method, body) in that_name_codex() {
        assert_eq!(refused(method, &body, &with_codex()), None, "{method:?}");
        assert_eq!(
            refused(method, &body, &Granted::none()),
            Some(ApiError::Unsupported {
                what: "codex".to_owned()
            }),
            "{method:?}"
        );
    }
}

/// `claude` is a word of the same field, so an older computer and a phone without `codex` never
/// meet it; a provider no version names is refused from anyone.
#[test]
fn a_provider_is_named_only_by_a_phone_given_codex() {
    let mut fields = Vec::new();
    for (method, mut body) in that_name_codex() {
        let named = ["provider", "leadProvider"]
            .into_iter()
            .find(|field| body.get(field).is_some());
        let Some(field) = named else {
            continue;
        };
        fields.push(field);
        body[field] = json!("claude");
        assert_eq!(refused(method, &body, &with_codex()), None, "{method:?}");
        assert!(
            refused(method, &body, &Granted::none()).is_some(),
            "{method:?}"
        );
        body[field] = json!("gemini");
        assert_eq!(
            refused(method, &body, &with_codex()),
            Some(ApiError::Unsupported {
                what: "provider".to_owned()
            }),
            "{method:?}"
        );
        body.as_object_mut().unwrap().remove(field);
        assert_eq!(refused(method, &body, &Granted::none()), None, "{method:?}");
    }
    assert_eq!(fields, ["provider", "provider", "provider", "leadProvider"]);
}

/// Which of an account's two leads says nothing without the account.
#[test]
fn a_new_project_names_whose_lead_it_gets_with_the_account() {
    let written = json!({
        "key": "k-4", "folders": ["f1"], "lead": INSTANCE, "leadProvider": "codex",
    });
    let create: CreateCrewProject = from_json(written.clone());
    assert_eq!(create.lead_provider, Some(Provider::Codex));
    pins(&create, written.clone());
    let mut nobodys = written;
    nobodys.as_object_mut().unwrap().remove("lead");
    assert_eq!(
        refused(Method::CreateCrewProject, &nobodys, &with_codex()),
        Some(ApiError::Invalid {
            field: "leadProvider".to_owned()
        })
    );
}

#[test]
fn a_start_carries_whom_it_is_with() {
    let written = json!({
        "account": INSTANCE, "folder": "f1", "key": "k-1", "text": "hi", "provider": "codex",
    });
    let start: StartConversation = from_json(written.clone());
    assert_eq!(start.provider, Some(Provider::Codex));
    assert_eq!(serde_json::to_value(&start).unwrap()["provider"], "codex");
    assert_eq!(
        start.into_start_chat("/work".to_owned()).provider,
        Some(Provider::Codex)
    );
    pins(
        &AccountOptionsQuery {
            account: instance(),
            provider: Some(Provider::Codex),
        },
        json!({ "account": INSTANCE, "provider": "codex" }),
    );
}

#[test]
fn a_refusal_says_what_codex_lacks_and_keeps_its_category() {
    let error = ApiError::CodexBlocked {
        block: CodexBlock {
            account: instance(),
            problem: CodexProblem::SignedOut,
            server: None,
        },
    };
    pins(
        &error,
        json!({ "code": "codexBlocked", "params": {
            "block": { "account": INSTANCE, "problem": "signedOut" },
        } }),
    );
    let RemoteError { code, .. } = error.to_remote();
    assert_eq!(code, ErrorCode::Unavailable);
    assert_eq!(ApiError::from_remote(&error.to_remote()), error);
}

#[test]
fn the_panel_lists_the_speeds_and_a_phone_picks_one() {
    let modes = PanelModes {
        tiers: vec![PanelTier {
            id: "fast".to_owned(),
            label: "Fast".to_owned(),
            description: Some("1.5x speed".to_owned()),
        }],
        tier: Some("fast".to_owned()),
        is_switching_tier: true,
        ..PanelModes::default()
    };
    let mut written = serde_json::to_value(PanelModes::default()).unwrap();
    for field in ["tiers", "tier", "isSwitchingTier"] {
        assert!(
            written.get(field).is_none(),
            "{field} is not said of Claude"
        );
    }
    written["tiers"] = json!([{ "id": "fast", "label": "Fast", "description": "1.5x speed" }]);
    written["tier"] = json!("fast");
    written["isSwitchingTier"] = json!(true);
    pins(&modes, written);
    for (tier, action) in [
        (
            Some("fast".to_owned()),
            json!({ "kind": "tier", "tier": "fast" }),
        ),
        (None, json!({ "kind": "tier" })),
    ] {
        pins(
            &ChangeChatSetting {
                chat: chat(),
                key: "k-1".to_owned(),
                action: ChatSettingAction::Tier { tier },
            },
            json!({ "chat": chat_json(), "key": "k-1", "action": action }),
        );
    }
    let odd =
        json!({ "chat": chat_json(), "key": "k-1", "action": { "kind": "tier", "tier": "a\nb" } });
    assert_eq!(
        refused(Method::ChatSetting, &odd, &with_codex()),
        Some(ApiError::Invalid {
            field: "tier".to_owned()
        })
    );
}

#[test]
fn an_accounts_codex_is_a_worker_of_its_own() {
    pins(
        &CrewWorkerRef::Codex(instance()),
        json!({ "codex": INSTANCE }),
    );
    pins(&CrewWorkerKind::AccountCodex, json!("account_codex"));
    pins(&CrewQuotaSource::AccountCodex, json!("account_codex"));
    let end: EndCrewRest = from_json(json!({ "worker": { "codex": INSTANCE } }));
    assert_eq!(end.worker, CrewWorkerRef::Codex(instance()));
    let add: AddCrewMember = from_json(json!({
        "key": "k-3", "project": "g1a2b3", "member": crew_member(&json!({ "codex": INSTANCE })),
    }));
    assert_eq!(add.member.worker, CrewWorkerRef::Codex(instance()));
}

/// Asked through the dispatcher, a session gets Codex by the feature alone: the capability of
/// the same name in its hello gives nothing.
#[test]
fn a_session_gets_codex_by_asking_for_the_feature() {
    let told = |hello: &Value| {
        let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
        let mut computer = FakeComputer::default();
        let mut limits = RateLimits::new();
        let mut ask = |method: Method, body: &Value| {
            let request = Request {
                id: RequestId(1),
                method: method.name().to_owned(),
                body: Zeroizing::new(body.to_string().into_bytes()),
            };
            dispatcher
                .handle(&mut computer, &mut limits, &request, Instant::now())
                .map(|answer| serde_json::from_slice::<Value>(&answer).unwrap())
        };
        let info = ask(Method::GetComputer, hello).unwrap();
        let start = json!({
            "account": INSTANCE, "folder": "f1", "key": "k-1", "text": "hi", "provider": "codex",
        });
        (info, ask(Method::StartChat, &start).is_ok())
    };
    let capabilities = [Capability::V1, Capability::PHONE, &[Capability::Codex]].concat();
    let chat = json!({ "protocol": 1, "capabilities": capabilities });
    let (info, may_start) = told(&json!({ "chat": chat, "features": ["codex"] }));
    assert_eq!(info["features"], json!(["codex"]));
    assert!(may_start);
    let given = |info: &Value| {
        info["chat"]["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("codex"))
    };
    assert!(!given(&info), "it is the feature that says so");
    let (info, may_start) = told(&json!({ "chat": chat }));
    assert!(!may_start && !given(&info));
    assert!(
        info.get("features")
            .is_none_or(|features| features == &json!([]))
    );
}
