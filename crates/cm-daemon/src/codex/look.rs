//! One look at an account's Codex: who is signed in, how much of the quota is used, and which
//! models there are, each as the official program says. What it says names somebody, so nothing
//! of it is logged.

use cm_proto::CodexSignIn;
use serde_json::{Value, json};

use super::link::{Link, Unanswered};
use super::reading::{self, Limits, Models};

/// `model/list` has a dozen models on one page.
const MAX_PAGES: usize = 10;

/// Why somebody looks, which decides how far an answer is believed and what is asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Cause {
    /// OpenAI just refused the sign-in: it is to be renewed, which tells whether it ended.
    pub(super) is_doubted: bool,
    /// Somebody just signed in: one that had ended before has not any more.
    pub(super) is_fresh: bool,
    /// The quota was used, or is only to be read again: the models are left out.
    pub(super) is_brief: bool,
}

impl Cause {
    /// Of one look that does for both.
    pub(super) fn and(self, other: Self) -> Self {
        Self {
            is_doubted: self.is_doubted || other.is_doubted,
            is_fresh: self.is_fresh || other.is_fresh,
            is_brief: self.is_brief && other.is_brief,
        }
    }
}

/// What one look came to.
#[derive(Default)]
pub(super) struct Found {
    /// `None` when Codex cannot tell now, as without a network: what was seen before stays.
    pub(super) sign_in: Option<CodexSignIn>,
    /// `None` unless OpenAI said it.
    pub(super) limits: Option<Limits>,
    pub(super) models: Option<Models>,
}

/// Looks at everything; `before` is who was signed in as last seen.
pub(super) async fn look(link: &Link, before: &CodexSignIn, cause: Cause) -> Found {
    let offered = async {
        if cause.is_brief {
            None
        } else {
            models(link).await
        }
    };
    let (mut found, models) = tokio::join!(sign_in_and_limits(link, cause), offered);
    found.models = models;
    // A service that has just begun may still name somebody whose sign-in ended: only that
    // OpenAI answers to it says that it works again.
    let is_believed = cause.is_fresh || found.limits.is_some();
    if !is_believed && has_ended_for(before, found.sign_in.as_ref()) {
        found.sign_in = None;
    }
    found
}

async fn sign_in_and_limits(link: &Link, cause: Cause) -> Found {
    let mut sign_in = who(link, cause.is_doubted).await;
    let mut limits = None;
    if is_on_a_plan(sign_in.as_ref()) {
        let mut read = read_limits(link).await;
        if matches!(read, Err(NoLimits::Refused)) {
            if !cause.is_doubted {
                sign_in = who(link, true).await;
            }
            if is_on_a_plan(sign_in.as_ref()) {
                read = read_limits(link).await;
            }
        }
        limits = read.unwrap_or_default();
    }
    Found {
        sign_in,
        limits,
        models: None,
    }
}

/// Who is signed in, or was until OpenAI would not renew it; `None` when Codex cannot tell now.
/// With `renews`, Codex has the sign-in renewed first.
pub(super) async fn who(link: &Link, renews: bool) -> Option<CodexSignIn> {
    let mut answer = link
        .ask("account/read", json!({ "refreshToken": renews }))
        .await;
    if matches!(answer, Err(Unanswered::Refused(_))) {
        // One that has just begun finds out by this that the sign-in ended, and says so only
        // the next time.
        answer = link.ask("account/read", json!({})).await;
    }
    let sign_in = reading::sign_in(&answer.ok()?)?;
    if sign_in != CodexSignIn::SignedOut {
        return Some(sign_in);
    }
    // Without these two it would answer with a token.
    let asked = json!({ "includeToken": false, "refreshToken": false });
    let status = link.ask("getAuthStatus", asked).await.ok()?;
    Some(if reading::holds_sign_in(&status)? {
        CodexSignIn::Ended { email: None }
    } else {
        CodexSignIn::SignedOut
    })
}

/// Why the quota was not read.
pub(super) enum NoLimits {
    /// OpenAI does not take the sign-in.
    Refused,
    /// Nobody said.
    Unsaid,
}

/// How much of the quota is used; `None` where the answer has no limits of the account's own.
pub(super) async fn read_limits(link: &Link) -> Result<Option<Limits>, NoLimits> {
    let asked = json!({ "excludeResetCreditDetails": true });
    match link.ask("account/rateLimits/read", asked).await {
        Ok(answer) => Ok(Limits::read(&answer)),
        Err(Unanswered::Refused(error)) if says_unauthorized(&error) => Err(NoLimits::Refused),
        Err(_) => Err(NoLimits::Unsaid),
    }
}

async fn models(link: &Link) -> Option<Models> {
    let mut pages: Vec<Value> = Vec::new();
    loop {
        let cursor = pages.last().and_then(reading::next_cursor);
        if pages.len() == MAX_PAGES || (cursor.is_none() && !pages.is_empty()) {
            break;
        }
        let asked = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        // A part of them would read as if the others were gone.
        pages.push(link.ask("model/list", asked).await.ok()?);
    }
    reading::models(&pages)
}

/// Whether an error of the official program passes on that OpenAI knows no such sign-in.
fn says_unauthorized(error: &Value) -> bool {
    let words = error["message"].as_str().unwrap_or_default();
    words.contains("401 Unauthorized")
}

fn is_on_a_plan(sign_in: Option<&CodexSignIn>) -> bool {
    matches!(sign_in, Some(CodexSignIn::SignedIn { is_key: false, .. }))
}

/// Whether `now` names whom `before` says has ended.
fn has_ended_for(before: &CodexSignIn, now: Option<&CodexSignIn>) -> bool {
    match (before, now) {
        (
            CodexSignIn::Ended { email: before },
            Some(CodexSignIn::SignedIn {
                email,
                is_key: false,
                ..
            }),
        ) => before == email,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::link::testing::{Asked, scripted};
    use super::*;

    const UNREAD: CodexSignIn = CodexSignIn::Unread;

    /// The answers of the official program 0.180.0, with a made-up person.
    fn signed_in() -> Value {
        json!({
            "account": {
                "type": "chatgpt", "email": "zoe@example.com", "planType": "plus",
                "workspaceName": null,
            },
            "userId": "user-made-up",
            "requiresOpenaiAuth": true,
            "workspaceRouting": null,
        })
    }

    fn nobody() -> Value {
        json!({
            "account": null, "userId": null, "requiresOpenaiAuth": true, "workspaceRouting": null,
        })
    }

    fn keeps(what: Value) -> Value {
        json!({ "authMethod": what, "authToken": null, "requiresOpenaiAuth": true })
    }

    fn limits() -> Value {
        json!({ "rateLimits": {
            "limitId": "codex", "limitName": null, "secondary": null, "credits": null,
            "primary": { "usedPercent": 44, "windowDurationMins": 300, "resetsAt": 1_798_049_730 },
            "planType": "plus", "rateLimitReachedType": null,
        }})
    }

    fn page(models: &[&str], next: Option<&str>) -> Value {
        let models: Vec<Value> = models
            .iter()
            .map(|model| json!({ "id": model, "model": model, "displayName": model, "hidden": false }))
            .collect();
        json!({ "data": models, "nextCursor": next })
    }

    fn refusal(message: &str) -> Result<Value, Value> {
        Err(json!({ "code": -32603, "message": message }))
    }

    fn unauthorized() -> Result<Value, Value> {
        refusal(
            "failed to fetch codex rate limits: GET https://example.com/usage failed: \
             401 Unauthorized; content-type=application/json; body={}",
        )
    }

    fn zoe() -> CodexSignIn {
        CodexSignIn::SignedIn {
            email: Some("zoe@example.com".into()),
            plan: Some("plus".into()),
            is_key: false,
        }
    }

    fn ended() -> CodexSignIn {
        CodexSignIn::Ended {
            email: Some("zoe@example.com".into()),
        }
    }

    /// What a brief look finds, and what it asked, where each answer is given in turn.
    async fn find(
        before: &CodexSignIn,
        cause: Cause,
        answers: Vec<(&'static str, Result<Value, Value>)>,
    ) -> (Found, Vec<Asked>) {
        let (link, asked) = scripted(answers).await;
        let cause = Cause {
            is_brief: true,
            ..cause
        };
        let found = look(&link, before, cause).await;
        let asked = asked.lock().unwrap().clone();
        (found, asked)
    }

    #[tokio::test]
    async fn a_look_reads_who_it_is_the_quota_and_the_models() {
        let (link, asked) = scripted(vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", Ok(limits())),
            ("model/list", Ok(page(&["one", "two"], Some("2")))),
            ("model/list", Ok(page(&["three"], None))),
        ])
        .await;
        let found = look(&link, &UNREAD, Cause::default()).await;
        assert_eq!(found.sign_in, Some(zoe()));
        assert!(found.limits.is_some());
        let models = found.models.unwrap().models;
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["one", "two", "three"]);
        let asked = asked.lock().unwrap();
        let of = |method: &str| -> Vec<Value> {
            let asked = asked.iter().filter(|asked| asked.0 == method);
            asked.map(|asked| asked.1.clone()).collect()
        };
        assert_eq!(of("account/read"), [json!({ "refreshToken": false })]);
        assert_eq!(of("model/list"), [json!({}), json!({ "cursor": "2" })]);
    }

    #[tokio::test]
    async fn a_part_of_the_models_is_none() {
        let (link, _) = scripted(vec![
            ("model/list", Ok(page(&["one"], Some("2")))),
            ("model/list", refusal("no")),
        ])
        .await;
        assert!(models(&link).await.is_none());
    }

    #[tokio::test]
    async fn nobody_signed_in_is_not_one_that_ended() {
        for (kept, expected) in [
            (Value::Null, CodexSignIn::SignedOut),
            (json!("chatgpt"), CodexSignIn::Ended { email: None }),
        ] {
            let answers = vec![
                ("account/read", Ok(nobody())),
                ("getAuthStatus", Ok(keeps(kept))),
            ];
            let (found, asked) = find(&zoe(), Cause::default(), answers).await;
            assert_eq!(found.sign_in, Some(expected));
            assert!(found.limits.is_none());
            assert_eq!(
                asked[1].1,
                json!({ "includeToken": false, "refreshToken": false }),
                "no answer has a token"
            );
        }
    }

    #[tokio::test]
    async fn a_service_that_has_just_begun_says_only_later_that_it_ended() {
        let answers = vec![
            ("account/read", refusal("the refresh token has expired")),
            ("account/read", Ok(nobody())),
            ("getAuthStatus", Ok(keeps(json!("chatgpt")))),
        ];
        let (found, _) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(CodexSignIn::Ended { email: None }));
    }

    #[tokio::test]
    async fn without_a_network_nothing_is_known_and_nobody_is_signed_out() {
        let offline = || refusal("workspace routing discovery failed");
        let answers = vec![("account/read", offline()), ("account/read", offline())];
        let (found, _) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, None);
        // Nor does a quota that cannot be read say anything.
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", refusal("error sending request")),
        ];
        let (found, asked) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!((found.sign_in, asked.len()), (Some(zoe()), 2));
        assert!(found.limits.is_none());
    }

    #[tokio::test]
    async fn one_that_openai_refuses_is_renewed_and_read_again() {
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", unauthorized()),
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", Ok(limits())),
        ];
        let (found, asked) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(zoe()));
        assert!(found.limits.is_some());
        assert_eq!(asked[2].1, json!({ "refreshToken": true }));

        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", unauthorized()),
            ("account/read", Ok(nobody())),
            ("getAuthStatus", Ok(keeps(json!("chatgpt")))),
        ];
        let (found, _) = find(&zoe(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(CodexSignIn::Ended { email: None }));
        assert!(found.limits.is_none());
    }

    #[tokio::test]
    async fn a_doubted_one_is_renewed_at_once_and_only_once() {
        let cause = Cause {
            is_doubted: true,
            ..Cause::default()
        };
        let answers = vec![
            ("account/read", Ok(signed_in())),
            ("account/rateLimits/read", unauthorized()),
            ("account/rateLimits/read", unauthorized()),
        ];
        let (found, asked) = find(&zoe(), cause, answers).await;
        assert_eq!(found.sign_in, Some(zoe()), "Codex still counts it as good");
        assert_eq!(asked[0].1, json!({ "refreshToken": true }));
        assert_eq!(asked.len(), 3);
    }

    #[tokio::test]
    async fn one_that_ended_is_back_only_when_openai_answers_to_it() {
        let named = || ("account/read", Ok(signed_in()));
        let offline = ("account/rateLimits/read", refusal("error sending request"));
        let answers = vec![named(), offline.clone()];
        let (found, _) = find(&ended(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, None, "its file still names them");

        let answers = vec![named(), ("account/rateLimits/read", Ok(limits()))];
        let (found, _) = find(&ended(), Cause::default(), answers).await;
        assert_eq!(found.sign_in, Some(zoe()));

        let fresh = Cause {
            is_fresh: true,
            ..Cause::default()
        };
        let answers = vec![named(), offline.clone()];
        let (found, _) = find(&ended(), fresh, answers).await;
        assert_eq!(found.sign_in, Some(zoe()));

        let another = CodexSignIn::Ended {
            email: Some("ann@example.com".into()),
        };
        let (found, _) = find(&another, Cause::default(), vec![named(), offline]).await;
        assert_eq!(found.sign_in, Some(zoe()));
    }

    #[tokio::test]
    async fn a_key_has_no_quota() {
        let key = json!({ "account": { "type": "apiKey" }, "requiresOpenaiAuth": true });
        let answers = vec![("account/read", Ok(key))];
        let (found, asked) = find(&UNREAD, Cause::default(), answers).await;
        let expected = CodexSignIn::SignedIn {
            email: None,
            plan: None,
            is_key: true,
        };
        assert_eq!((found.sign_in, asked.len()), (Some(expected), 1));
    }
}
