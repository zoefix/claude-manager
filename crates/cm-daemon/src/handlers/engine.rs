//! `engine.*`: the account's two sign-ins of Claude Code (`docs/engines.md`). Only the app's own
//! windows may start or finish a sign-in, or end one: it is a person's click.

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_instance::{EnginePlace, SignedInPlace};
use cm_model::{InstanceId, Provider, SessionId};
use cm_proto::{
    ApiError, AuthorizeEngine, BrowserStatus, ClaudeEngine, ClaudeEngineStanding, ClaudeEngines,
    ClientKind, DeclineEngineOffer, DesktopApp, EngineAuthorization, EngineAuthorizationTarget,
    ErrorCode, InstanceState, InstanceTarget, OpenBrowser, SignOutEngine, SubmitEngineCode,
    is_authorization_id, provider,
};

use super::browser;
use crate::daemon::Daemon;
use crate::engines::authorize::{Prepared, SignInPort};
use crate::engines::launch::{is_same_email, key_comes_first};
use crate::resolve;
use crate::runtime::{Account, SessionIo};

/// The longest address there is, in bytes.
const MAX_EMAIL: usize = 254;

pub(crate) async fn authorize(
    daemon: &Arc<Daemon>,
    client: ClientKind,
    params: AuthorizeEngine,
) -> Result<EngineAuthorization, ApiError> {
    app_only(client)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    provider::require(&instance, Provider::Claude)?;
    let port = AccountPort {
        daemon: Arc::downgrade(daemon),
        instance: instance.id,
    };
    Ok(daemon
        .authorizations
        .start(Arc::new(port), instance.id, params.engine, params.is_sso))
}

pub(crate) fn submit_code(
    daemon: &Daemon,
    client: ClientKind,
    params: &SubmitEngineCode,
) -> Result<EngineAuthorization, ApiError> {
    app_only(client)?;
    daemon
        .authorizations
        .submit(checked(&params.id)?, &params.code)
}

pub(crate) async fn open_page(
    daemon: &Daemon,
    client: ClientKind,
    params: EngineAuthorizationTarget,
) -> Result<BrowserStatus, ApiError> {
    app_only(client)?;
    let (instance, page) = daemon.authorizations.page(checked(&params.id)?)?;
    browser::open(
        daemon,
        OpenBrowser {
            instance,
            url: Some(page),
        },
    )
    .await
}

pub(crate) fn cancel(
    daemon: &Daemon,
    client: ClientKind,
    params: &EngineAuthorizationTarget,
) -> Result<(), ApiError> {
    app_only(client)?;
    daemon.authorizations.cancel(checked(&params.id)?)
}

pub(crate) async fn refresh(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ClaudeEngines, ApiError> {
    let (account, _) = running(daemon, &params.instance).await?;
    account.read_engines().await
}

pub(crate) async fn sign_out(
    daemon: &Daemon,
    client: ClientKind,
    params: SignOutEngine,
) -> Result<ClaudeEngines, ApiError> {
    app_only(client)?;
    let (account, id) = running(daemon, &params.instance).await?;
    let (place, _) = account.engine_place(params.engine).await?;
    tracing::info!(instance = %id, engine = params.engine.as_str(), "signing Claude Code out");
    account.engine_sign_out(place).await?;
    account.refresh_signed_in(1);
    account.read_engines().await
}

pub(crate) async fn decline_offer(
    daemon: &Daemon,
    client: ClientKind,
    params: DeclineEngineOffer,
) -> Result<(), ApiError> {
    app_only(client)?;
    let email = params.email.as_deref();
    if email.is_some_and(|email| email.trim().is_empty() || email.len() > MAX_EMAIL) {
        return Err(ApiError::invalid_request("not an address"));
    }
    let instance = resolve::instance(daemon, &params.instance).await?;
    daemon.engine_offers.decline(instance.id, email).await
}

async fn running(daemon: &Daemon, reference: &str) -> Result<(Account, InstanceId), ApiError> {
    let (instance, handle) = resolve::handle(daemon, reference).await?;
    provider::require(&instance, Provider::Claude)?;
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    match handle.account() {
        Some(account) if is_running => Ok((account.clone(), instance.id)),
        _ => Err(
            ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
                .with_param("account", instance.command()),
        ),
    }
}

fn checked(id: &str) -> Result<&str, ApiError> {
    if is_authorization_id(id) {
        Ok(id)
    } else {
        Err(ApiError::invalid_request("not an authorization's id"))
    }
}

fn app_only(client: ClientKind) -> Result<(), ApiError> {
    if client == ClientKind::Gui {
        return Ok(());
    }
    Err(ApiError::invalid_request(
        "only the app's windows may do this",
    ))
}

/// An account's own Linux, for a sign-in of Claude Code.
struct AccountPort {
    daemon: Weak<Daemon>,
    instance: InstanceId,
}

impl AccountPort {
    async fn account(&self, starts: bool) -> Result<Account, ApiError> {
        let daemon = self
            .daemon
            .upgrade()
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))?;
        let (instance, handle) = resolve::handle(&daemon, &self.instance.to_string()).await?;
        // It may have gone since this began.
        provider::require(&instance, Provider::Claude)?;
        if starts {
            let status = handle.start(true).await?;
            if let InstanceState::Failed { error } = status.state {
                return Err(error);
            }
        }
        handle.account().cloned().ok_or_else(|| {
            ApiError::new(ErrorCode::InstanceNotRunning, "accounts cannot run here")
                .with_param("account", instance.command())
        })
    }
}

#[async_trait]
impl SignInPort for AccountPort {
    async fn prepare(&self, engine: ClaudeEngine) -> Result<Prepared, ApiError> {
        let account = self.account(true).await?;
        let (place, engines) = account.engine_place(engine).await?;
        let state = engines.of(engine);
        match (engine, state.state) {
            (ClaudeEngine::Desktop, ClaudeEngineStanding::SignedOut) => Err(ApiError::new(
                ErrorCode::EngineSignedOut,
                "Claude Desktop is not signed in",
            )
            .with_param("engine", engine.as_str())),
            (ClaudeEngine::Desktop, standing) => {
                // A key or a token would come before the account once it is signed in.
                let found = account.engine_signed_in(place).await?;
                if found.has_key {
                    return Err(key_comes_first(state.email.as_deref()));
                }
                let is_desktops = found.is_signed_in
                    && match (&found.email, &state.email) {
                        (Some(found), Some(desktop)) => is_same_email(found, desktop),
                        _ => false,
                    };
                Ok(Prepared {
                    place,
                    email: state.email.clone(),
                    is_done: standing == ClaudeEngineStanding::Ready && is_desktops,
                    // Google Chrome in Linux reaches Claude Code's own listener there.
                    may_finish_without_code: true,
                })
            }
            // Whoever signs in: only a sign-in that ended says whose it was.
            (ClaudeEngine::Cli, standing) => Ok(Prepared {
                place,
                email: state
                    .email
                    .clone()
                    .filter(|_| standing == ClaudeEngineStanding::Ended),
                is_done: false,
                may_finish_without_code: true,
            }),
        }
    }

    async fn prepare_browser(&self, installing: &(dyn Fn() + Send + Sync)) -> Result<(), ApiError> {
        let account = self.account(false).await?;
        if account.has_browser().await {
            return Ok(());
        }
        installing();
        // Goes on by itself should the person give up: the account needs it anyway.
        account
            .prepare_desktop(DesktopApp::Chrome, &mut |_| {})
            .await
    }

    async fn open(
        &self,
        place: EnginePlace,
        args: Vec<String>,
        session: SessionId,
    ) -> Result<SessionIo, ApiError> {
        self.account(false)
            .await?
            .open_sign_in(place, args, session)
            .await
    }

    async fn signed_in(&self, place: EnginePlace) -> Result<SignedInPlace, ApiError> {
        self.account(false).await?.engine_signed_in(place).await
    }

    async fn sign_out(&self, place: EnginePlace) -> Result<(), ApiError> {
        self.account(false).await?.engine_sign_out(place).await
    }

    async fn read_again(&self) {
        if let Ok(account) = self.account(false).await {
            account.refresh_signed_in(1);
        }
    }
}
