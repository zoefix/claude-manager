use serde_json::{Value, json};

use super::*;

/// What Codex answered to `method`, by who was signed in then.
fn answers(method: &str) -> Value {
    let all: Value = serde_json::from_str(include_str!("reading/fixtures/account.json")).unwrap();
    all[method].clone()
}

fn model_list() -> Value {
    serde_json::from_str(include_str!("reading/fixtures/models.json")).unwrap()
}

/// `value` with each part of it, however deep, once left out and once of each other kind, under
/// the place of that part.
pub(super) fn changes(value: &Value) -> Vec<(String, Value)> {
    fn places(value: &Value, at: &str, found: &mut Vec<String>) {
        let parts: Vec<(String, &Value)> = match value {
            Value::Object(fields) => fields
                .iter()
                .map(|(key, part)| (key.clone(), part))
                .collect(),
            Value::Array(parts) => parts
                .iter()
                .enumerate()
                .map(|(index, part)| (index.to_string(), part))
                .collect(),
            _ => return,
        };
        for (key, part) in parts {
            let at = format!("{at}/{key}");
            places(part, &at, found);
            found.push(at);
        }
    }
    let kinds = [
        json!(null),
        json!(true),
        json!(-1),
        json!(1.5),
        json!(u64::MAX),
        json!(1e300),
        json!(""),
        json!("\u{202e}x\u{7}"),
        json!("9".repeat(5000)),
        json!([]),
        json!([[], {}, 3]),
        json!({}),
        json!({"type": 3, "data": [1]}),
    ];
    let mut found = Vec::new();
    places(value, "", &mut found);
    let mut changed = Vec::new();
    for at in found {
        for kind in &kinds {
            let mut value = value.clone();
            *value.pointer_mut(&at).unwrap() = kind.clone();
            changed.push((at.clone(), value));
        }
        let (parent, key) = at.rsplit_once('/').unwrap();
        let mut value = value.clone();
        match value.pointer_mut(parent).unwrap() {
            Value::Object(fields) => {
                fields.remove(key);
            }
            Value::Array(parts) => {
                parts.remove(key.parse().unwrap());
            }
            _ => unreachable!("only these have parts"),
        }
        changed.push((at, value));
    }
    changed
}

fn signed_in(email: Option<&str>, plan: Option<&str>) -> Option<CodexSignIn> {
    Some(CodexSignIn::SignedIn {
        email: email.map(str::to_owned),
        plan: plan.map(str::to_owned),
        is_key: false,
    })
}

#[test]
fn each_answer_says_who_is_signed_in() {
    let answers = answers("account/read");
    for (when, expected) in [
        ("nobody", Some(CodexSignIn::SignedOut)),
        ("ownProvider", Some(CodexSignIn::SignedOut)),
        (
            "key",
            Some(CodexSignIn::SignedIn {
                email: None,
                plan: None,
                is_key: true,
            }),
        ),
        ("chatgpt", signed_in(Some("zoe@example.com"), Some("plus"))),
        ("unknownPlan", signed_in(Some("zoe@example.com"), None)),
        ("ended", Some(CodexSignIn::SignedOut)),
        ("signedOut", Some(CodexSignIn::SignedOut)),
    ] {
        assert_eq!(sign_in(&answers[when]), expected, "{when}");
    }
}

/// `account/read` answers the same for the two.
#[test]
fn a_sign_in_that_ended_is_one_codex_still_holds() {
    let (read, status) = (answers("account/read"), answers("getAuthStatus"));
    assert_eq!(read["ended"], read["signedOut"]);
    for (when, expected) in [
        ("nobody", false),
        ("key", true),
        ("chatgpt", true),
        ("ended", true),
        ("signedOut", false),
    ] {
        assert_eq!(holds_sign_in(&status[when]), Some(expected), "{when}");
    }
    for unsaid in [json!({}), json!({"authMethod": 5}), json!(null), json!([])] {
        assert_eq!(holds_sign_in(&unsaid), None, "{unsaid}");
    }
}

#[test]
fn another_way_to_sign_in_counts_without_a_name() {
    for account in [
        json!({"type": "amazonBedrock", "usesCodexManagedCredentials": false}),
        json!({"type": "gcp"}),
        json!({"type": "later", "company": "Example"}),
        json!({"type": 3}),
        json!({}),
    ] {
        let answer = json!({"account": account, "requiresOpenaiAuth": true});
        assert_eq!(sign_in(&answer), signed_in(None, None), "{answer}");
    }
}

#[test]
fn an_address_and_a_plan_are_told_whole_or_not_at_all() {
    let read = |email: Value, plan: Value| {
        sign_in(&json!({"account": {"type": "chatgpt", "email": email, "planType": plan}}))
    };
    assert_eq!(
        read(
            json!(" zoe@example.com "),
            json!("enterprise_cbp_usage_based")
        ),
        signed_in(Some("zoe@example.com"), Some("enterprise_cbp_usage_based"))
    );
    for email in [
        json!(null),
        json!(7),
        json!(""),
        json!("zoe"),
        json!("zoe z@example.com"),
        json!("zoe@example.com\u{202e}"),
        json!(format!("{}@example.com", "z".repeat(MAX_EMAIL))),
    ] {
        let expected = signed_in(None, Some("pro"));
        assert_eq!(read(email.clone(), json!("pro")), expected, "{email}");
    }
    for plan in [
        json!(null),
        json!(7),
        json!(""),
        json!("unknown"),
        json!("two words"),
        json!("p".repeat(MAX_WORD + 1)),
    ] {
        let expected = signed_in(Some("zoe@example.com"), None);
        assert_eq!(
            read(json!("zoe@example.com"), plan.clone()),
            expected,
            "{plan}"
        );
    }
}

#[test]
fn an_answer_that_does_not_say_who_says_nothing() {
    for answer in [
        json!(null),
        json!([]),
        json!("zoe@example.com"),
        json!({}),
        json!({"account": 5, "requiresOpenaiAuth": true}),
        json!({"account": "zoe@example.com", "requiresOpenaiAuth": true}),
        json!({"account": [], "requiresOpenaiAuth": true}),
        json!({"error": {"code": -32603, "message": "workspace routing discovery failed"}}),
    ] {
        assert_eq!(sign_in(&answer), None, "{answer}");
    }
    let without_the_empty = json!({"requiresOpenaiAuth": true});
    assert_eq!(sign_in(&without_the_empty), Some(CodexSignIn::SignedOut));
}

#[test]
fn whatever_else_changes_somebody_stays_signed_in() {
    for (at, answer) in changes(&answers("account/read")["chatgpt"]) {
        let read = sign_in(&answer);
        if at == "/account" {
            continue;
        }
        let Some(CodexSignIn::SignedIn {
            email,
            plan,
            is_key,
        }) = read
        else {
            panic!("{at}: {read:?} of {answer}");
        };
        assert!(!is_key, "{at}");
        if at != "/account/email" {
            assert_eq!(email.as_deref(), Some("zoe@example.com"), "{at}");
        }
        if at != "/account/planType" {
            assert_eq!(plan.as_deref(), Some("plus"), "{at}");
        }
    }
}

#[test]
fn the_models_stand_as_codex_lists_them() {
    let read = models(&[model_list()]).unwrap();
    let ids: Vec<&str> = read.models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "gpt-6.3-astra",
            "gpt-6.2-sol",
            "gpt-6.2-astra",
            "gpt-6.1-terra",
            "gpt-6.1-sol",
            "gpt-6-astra",
            "gpt-6-sol",
            "gpt-6-luna",
            "gpt-5.6-sol",
            "gpt-5.6-terra",
            "gpt-5.6-luna",
            "gpt-5.5",
        ]
    );
    assert_eq!(read.default_model.as_deref(), Some("gpt-6.3-astra"));

    let efforts = |efforts: &[&str]| Some(efforts.iter().map(ToString::to_string).collect());
    let first = ModelChoice {
        id: "gpt-6.3-astra".to_owned(),
        label: "GPT-6.3-Astra".to_owned(),
        description: Some("Our most capable and intuitive model.".to_owned()),
        // Without `persistent`, which it lists last.
        efforts: efforts(&["low", "medium", "high", "xhigh", "max", "ultra"]),
        default_effort: Some("low".to_owned()),
        tiers: vec![ModelTier {
            id: "priority".to_owned(),
            label: "Fast".to_owned(),
            description: Some("2x speed, increased usage".to_owned()),
        }],
        ..ModelChoice::default()
    };
    assert_eq!(read.models[0], first);
    assert_eq!(read.models[3].label, "GPT-6.1 Terra");
    assert_eq!(
        read.models[11].efforts,
        efforts(&["low", "medium", "high", "xhigh"])
    );
    let default_effort = |id: &str| read.default_efforts.get(id).map(String::as_str);
    assert_eq!(read.default_efforts.len(), ids.len());
    assert_eq!(default_effort("gpt-6.3-astra"), Some("low"));
    assert_eq!(default_effort("gpt-5.5"), Some("medium"));
    for model in &read.models {
        assert_eq!(model.default_effort.as_deref(), default_effort(&model.id));
    }
}

#[test]
fn pages_join_in_order_and_a_model_told_twice_stands_once() {
    let whole = model_list();
    let listed = whole["data"].as_array().unwrap();
    let page = |models: &[Value], next: Value| json!({"data": models, "nextCursor": next});
    let pages = [
        page(&listed[..5], json!("5")),
        // The list moved on between the two.
        page(&listed[4..9], json!("9")),
        page(&listed[9..], json!(null)),
    ];
    let cursors: Vec<_> = pages.iter().map(next_cursor).collect();
    assert_eq!(cursors, [Some("5"), Some("9"), None]);
    assert_eq!(models(&pages), models(&[whole]));

    for last in [
        json!({}),
        json!({"nextCursor": ""}),
        json!({"nextCursor": 3}),
    ] {
        assert_eq!(next_cursor(&last), None, "{last}");
    }
}

#[test]
fn a_model_that_cannot_be_read_takes_no_other_with_it() {
    let whole = model_list();
    let three = json!({"data": whole["data"].as_array().unwrap()[6..9]});
    let around = models(std::slice::from_ref(&three)).unwrap().models;
    for (at, answer) in changes(&three) {
        if !at.starts_with("/data/1") {
            continue;
        }
        let read = models(std::slice::from_ref(&answer)).unwrap().models;
        assert!((2..=3).contains(&read.len()), "{at}: {read:?}");
        assert_eq!(read.first(), around.first(), "{at}");
        assert_eq!(read.last(), around.last(), "{at}");
    }
}

#[test]
fn a_model_shows_with_whatever_was_told_of_it() {
    let read = models(&[json!({"data": [
        {"id": "by-id", "displayName": " ", "description": 3, "supportedReasoningEfforts": []},
        {"id": "other", "model": "by-model", "displayName": "By\nmodel\u{202e}",
         "supportedReasoningEfforts": [{"reasoningEffort": "low"}, 3, {"effort": "x"}],
         "defaultReasoningEffort": "persistent", "isDefault": true},
        {"model": "odd-efforts", "supportedReasoningEfforts": [{"effort": "x"}], "isDefault": true},
        {"model": "long-running", "supportedReasoningEfforts": [{"reasoningEffort": "persistent"}]},
        {"model": "kept-back", "hidden": true, "isDefault": true},
        {"displayName": "Nameless"},
        {"model": "two words"},
    ]})])
    .unwrap();
    let of = |id: &str, label: &str, efforts: Option<&[&str]>| ModelChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        efforts: efforts.map(|efforts| efforts.iter().map(ToString::to_string).collect()),
        ..ModelChoice::default()
    };
    assert_eq!(
        read,
        Models {
            models: vec![
                of("by-id", "by-id", Some(&[])),
                of("by-model", "By model", Some(&["low"])),
                of("odd-efforts", "odd-efforts", None),
                of("long-running", "long-running", Some(&[])),
            ],
            default_model: Some("by-model".to_owned()),
            default_efforts: BTreeMap::new(),
        }
    );
}

#[test]
fn a_speed_shows_with_whatever_was_told_of_it() {
    let tiers = |told: Value| {
        let read = models(&[json!({"data": [{"model": "m", "serviceTiers": told}]})]);
        read.unwrap().models.remove(0).tiers
    };
    let tier = |id: &str, label: &str, description: Option<&str>| ModelTier {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.map(str::to_owned),
    };
    let told = json!([
        {"id": "priority", "name": " ", "description": 3},
        {"id": "priority", "name": "Again"},
        {"id": "default", "name": "Standard"},
        {"id": "two words", "name": "Odd"},
        {"name": "Nameless"},
        "flex",
        {"id": "flex", "name": "Flex\u{202e}", "description": "Slower,\nless usage"},
    ]);
    let read = [
        tier("priority", "priority", None),
        tier("flex", "Flex", Some("Slower, less usage")),
    ];
    assert_eq!(tiers(told), read);
    for none in [json!(null), json!({}), json!([]), json!("priority")] {
        assert_eq!(tiers(none.clone()), [], "{none}");
    }
    let many: Vec<Value> = (0..MAX_TIERS + 5)
        .map(|number| json!({"id": format!("t{number}")}))
        .collect();
    assert_eq!(tiers(json!(many)).len(), MAX_TIERS);
}

#[test]
fn what_holds_no_list_is_not_one() {
    assert_eq!(models(&[]), None);
    for page in [json!(null), json!({}), json!({"data": {}}), json!([1])] {
        assert_eq!(models(std::slice::from_ref(&page)), None, "{page}");
    }
    let none = json!({"data": [], "nextCursor": null});
    assert_eq!(models(&[json!({}), none]), Some(Models::default()));
    let many: Vec<Value> = (0..MAX_MODELS + 5)
        .map(|number| json!({"model": format!("m{number}")}))
        .collect();
    let read = models(&[json!({"data": many})]).unwrap();
    assert_eq!(read.models.len(), MAX_MODELS);
}
