//! Which engine a session starts with, decided in the running Linux just before it does: what
//! was read before may be old, and a sign-in that is not Claude Desktop's account is never used
//! as its engine.

use cm_instance::{InstanceError, InstanceRuntime, SignIns};
use cm_model::{ClaudeEngineSetting, Instance};
use cm_proto::{ApiError, ClaudeEngine, ClaudeEngineStanding, ClaudeEngines, ErrorCode};

use super::choice::{SessionEngine, refusal, view};

/// What a session starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EngineLaunch {
    pub(crate) env: Vec<(String, String)>,
    /// Read from Linux just now, for whoever shows it.
    pub(crate) seen: Option<ClaudeEngines>,
}

/// What a `claude` session asks for; `None` starts as ever, with nothing looked at.
fn wanted(engine: &SessionEngine, setting: ClaudeEngineSetting) -> Option<Wanted> {
    match engine {
        SessionEngine::Terminal if setting == ClaudeEngineSetting::Desktop => Some(Wanted::Desktop),
        SessionEngine::Terminal => None,
        SessionEngine::Conversation { choice, last, .. } => Some(match (choice, last, setting) {
            (Some(ClaudeEngine::Desktop), ..) => Wanted::Desktop,
            (Some(ClaudeEngine::Cli), ..) => Wanted::Cli,
            (None, Some(last), _) => Wanted::Last(*last),
            (None, None, ClaudeEngineSetting::Desktop) => Wanted::Desktop,
            (None, None, ClaudeEngineSetting::Cli) => Wanted::Cli,
            (None, None, ClaudeEngineSetting::Auto) => Wanted::Auto,
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Cli,
    Desktop,
    Auto,
    /// What the conversation last ran with.
    Last(ClaudeEngine),
}

impl Wanted {
    fn is_desktop(self) -> bool {
        matches!(self, Self::Desktop | Self::Last(ClaudeEngine::Desktop))
    }
}

/// What was last read is enough for Claude Code's own sign-in, which needs nothing of its own.
fn is_settled(wanted: Wanted, last: Option<&ClaudeEngines>) -> bool {
    !wanted.is_desktop()
        && last.is_some_and(|last| {
            last.cli.state == ClaudeEngineStanding::Ready
                && (wanted != Wanted::Auto || last.auto == Some(ClaudeEngine::Cli))
        })
}

/// The engine `request` starts with and what its `claude` gets for it. `last` is what was read
/// of the account before, `read` reads it now; `cwd` is the session's folder inside Linux. `is_unverified`:
/// Claude Code's own sign-in may be nobody's who may use it.
#[expect(clippy::too_many_arguments, reason = "one place decides by all of it")]
pub(crate) async fn decide(
    runtime: &InstanceRuntime,
    read: impl Future<Output = Result<SignIns, InstanceError>>,
    instance: &Instance,
    engine: &SessionEngine,
    is_session: bool,
    cwd: Option<&str>,
    last: Option<&ClaudeEngines>,
    is_unverified: bool,
) -> Result<EngineLaunch, ApiError> {
    let Some(wanted) = wanted(engine, instance.engine) else {
        return Ok(EngineLaunch::default());
    };
    if is_settled(wanted, last) {
        use_engine(engine, ClaudeEngine::Cli, false);
        return Ok(EngineLaunch::default());
    }
    let account = instance.command();
    let sign_ins = match read.await {
        Ok(sign_ins) => sign_ins,
        // Its own sign-in starts as ever; only another one has to be sure.
        Err(error) if !wanted.is_desktop() && !is_unverified => {
            tracing::warn!(instance = %instance.id, error = %crate::errors::Chain(&error), "could not read the account's sign-ins; Claude Code starts with its own");
            use_engine(engine, ClaudeEngine::Cli, false);
            return Ok(EngineLaunch::default());
        }
        Err(error) => return Err(failed(&error)),
    };
    let engines = view(&sign_ins);
    let picked = match wanted {
        Wanted::Cli => ClaudeEngine::Cli,
        Wanted::Desktop => ClaudeEngine::Desktop,
        Wanted::Auto => engines.auto.unwrap_or(ClaudeEngine::Cli),
        Wanted::Last(last) => engines.goes_on_with(last),
    };
    let is_strict = is_session;
    if let Some(error) = refusal(&engines, picked, &account) {
        return if is_strict {
            Err(error)
        } else {
            Ok(EngineLaunch {
                env: Vec::new(),
                seen: Some(engines),
            })
        };
    }
    let env = match picked {
        ClaudeEngine::Cli => Vec::new(),
        ClaudeEngine::Desktop => desktop(runtime, &sign_ins, &engines, cwd, &account).await?,
    };
    use_engine(engine, picked, !env.is_empty());
    Ok(EngineLaunch {
        env,
        seen: Some(engines),
    })
}

/// Claude Code's own word that the place is signed in as Claude Desktop's account: a key or a
/// token set for the whole Linux would come before it, and is not that account's.
async fn desktop(
    runtime: &InstanceRuntime,
    sign_ins: &SignIns,
    engines: &ClaudeEngines,
    cwd: Option<&str>,
    account: &str,
) -> Result<Vec<(String, String)>, ApiError> {
    let place = sign_ins.engines().desktop_place;
    let ready = runtime
        .prepare_engine_place(place, cwd, true)
        .await
        .map_err(|error| failed(&error))?;
    let signed_in = ready.signed_in.unwrap_or_default();
    let is_desktops = signed_in.is_signed_in
        && signed_in.email.as_deref().is_some_and(|email| {
            engines
                .desktop
                .email
                .as_deref()
                .is_some_and(|desktop| is_same_email(email, desktop))
        });
    if is_desktops {
        return Ok(ready.env);
    }
    let email = engines.desktop.email.as_deref();
    let error = if signed_in.has_key {
        key_comes_first(email)
    } else {
        not_desktops(
            email,
            "Claude Code says it would work with something else than the desktop account there",
        )
    };
    Err(error.with_param("account", account))
}

/// A key or a token set for the whole Linux comes before any account.
pub(crate) fn key_comes_first(email: Option<&str>) -> ApiError {
    not_desktops(
        email,
        "a key or a token set in this Linux comes before the desktop account",
    )
    .with_param("reason", "key")
}

fn not_desktops(email: Option<&str>, why: &str) -> ApiError {
    let error = ApiError::new(ErrorCode::EngineNotAuthorized, why)
        .with_param("engine", ClaudeEngine::Desktop.as_str());
    match email {
        Some(email) => error.with_param("email", email),
        None => error,
    }
}

pub(crate) fn is_same_email(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

fn use_engine(engine: &SessionEngine, used: ClaudeEngine, is_second: bool) {
    if let SessionEngine::Conversation { used: cell, .. } = engine {
        cell.set(used, is_second);
    }
}

pub(crate) fn failed(error: &InstanceError) -> ApiError {
    if let Some(reason) = unmakeable(error) {
        return ApiError::new(ErrorCode::EngineNotAuthorized, error.to_string())
            .with_param("engine", ClaudeEngine::Desktop.as_str())
            .with_param("reason", reason);
    }
    ApiError::internal(format!(
        "the account's sign-ins could not be read: {}",
        crate::errors::Chain(error)
    ))
}

/// Why the second place cannot be made in this Linux, where a person can mend it.
fn unmakeable(error: &InstanceError) -> Option<&'static str> {
    match error {
        InstanceError::GuestCommand { detail, .. } => match detail.as_str() {
            cm_instance::OWN_IS_A_LINK => Some("link"),
            cm_instance::TAKEN => Some("taken"),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ClaudeEngineState;

    use super::*;

    fn engines(cli: ClaudeEngineStanding, auto: Option<ClaudeEngine>) -> ClaudeEngines {
        let state = |state| ClaudeEngineState {
            state,
            email: None,
            authorized_as: None,
            organization: None,
        };
        ClaudeEngines {
            cli: state(cli),
            desktop: state(ClaudeEngineStanding::SignedOut),
            auto,
            is_one_sign_in: false,
            second_email: None,
            desktop_sign_in: None,
        }
    }

    fn conversation(choice: Option<ClaudeEngine>) -> SessionEngine {
        SessionEngine::Conversation {
            choice,
            last: None,
            used: Default::default(),
        }
    }

    #[test]
    fn a_terminal_keeps_claude_codes_own_unless_the_account_says_desktop() {
        for setting in [ClaudeEngineSetting::Auto, ClaudeEngineSetting::Cli] {
            assert_eq!(wanted(&SessionEngine::Terminal, setting), None);
        }
        assert_eq!(
            wanted(&SessionEngine::Terminal, ClaudeEngineSetting::Desktop),
            Some(Wanted::Desktop)
        );
    }

    #[test]
    fn a_conversations_choice_comes_before_the_accounts_setting() {
        assert_eq!(
            wanted(
                &conversation(Some(ClaudeEngine::Cli)),
                ClaudeEngineSetting::Desktop
            ),
            Some(Wanted::Cli)
        );
        assert_eq!(
            wanted(&conversation(None), ClaudeEngineSetting::Desktop),
            Some(Wanted::Desktop)
        );
        assert_eq!(
            wanted(&conversation(None), ClaudeEngineSetting::Auto),
            Some(Wanted::Auto)
        );
    }

    #[test]
    fn a_conversation_goes_on_with_what_it_last_ran_with() {
        let last = |choice, last| SessionEngine::Conversation {
            choice,
            last: Some(last),
            used: Default::default(),
        };
        for setting in [
            ClaudeEngineSetting::Auto,
            ClaudeEngineSetting::Cli,
            ClaudeEngineSetting::Desktop,
        ] {
            for engine in ClaudeEngine::ALL {
                assert_eq!(
                    wanted(&last(None, engine), setting),
                    Some(Wanted::Last(engine))
                );
            }
            assert_eq!(
                wanted(
                    &last(Some(ClaudeEngine::Desktop), ClaudeEngine::Cli),
                    setting
                ),
                Some(Wanted::Desktop),
                "an explicit choice comes first"
            );
        }
    }

    #[test]
    fn only_claude_codes_own_sign_in_is_taken_from_what_was_read_before() {
        let ready = engines(ClaudeEngineStanding::Ready, Some(ClaudeEngine::Cli));
        assert!(is_settled(Wanted::Cli, Some(&ready)));
        assert!(is_settled(Wanted::Auto, Some(&ready)));
        assert!(is_settled(Wanted::Last(ClaudeEngine::Cli), Some(&ready)));
        assert!(!is_settled(
            Wanted::Last(ClaudeEngine::Desktop),
            Some(&ready)
        ));
        assert!(!is_settled(Wanted::Desktop, Some(&ready)));
        assert!(!is_settled(Wanted::Auto, None));
        for standing in [ClaudeEngineStanding::SignedOut, ClaudeEngineStanding::Ended] {
            let other = engines(standing, Some(ClaudeEngine::Cli));
            assert!(!is_settled(Wanted::Cli, Some(&other)), "{standing:?}");
        }
    }
}
