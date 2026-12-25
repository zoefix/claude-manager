use cm_proto::{ApiError, BrowserStatus, ClaudeExtensionStatus, InstanceTarget, OpenBrowser};

use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn open(daemon: &Daemon, params: OpenBrowser) -> Result<BrowserStatus, ApiError> {
    open_checked(daemon, params, None).await
}

/// Claude Code asked for a sign-in (`/login`, or one the app started). Only Claude's
/// authorization pages become sign-ins, and Linux cannot flood them (`guest_browser`); with the
/// browser in Linux, only one the app started takes the focus (`open_in_linux`).
pub(crate) async fn open_login(
    daemon: &Daemon,
    request: cm_proto::LoginRequest,
) -> Result<BrowserStatus, ApiError> {
    open_checked(
        daemon,
        OpenBrowser {
            instance: request.instance,
            url: Some(request.url),
        },
        Some(request.request_id),
    )
    .await
}

async fn open_checked(
    daemon: &Daemon,
    params: OpenBrowser,
    login: Option<cm_model::LoginRequestId>,
) -> Result<BrowserStatus, ApiError> {
    if let Some(url) = params.url.as_deref() {
        crate::guest_browser::validate_url(url)?;
    }
    open_in_linux(daemon, params, login).await
}

/// Shows the page in the account's Google Chrome (`crate::guest_browser`). This computer has no
/// browser running for it, so the answer says stopped; a sign-in waiting for that page is done
/// with, since there is nothing more to hand on. One that still waits for Chrome stays: asking
/// for its page tries an installation that failed again.
async fn open_in_linux(
    daemon: &Daemon,
    params: OpenBrowser,
    login: Option<cm_model::LoginRequestId>,
) -> Result<BrowserStatus, ApiError> {
    let id = params.instance;
    let instance = daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    if daemon.shutdown.is_cancelled() {
        return Err(ApiError::disconnected());
    }
    let pending: Vec<_> = daemon
        .logins
        .pending()
        .into_iter()
        .filter(|request| request.instance == id)
        .collect();
    if let Some(request) = login
        && !pending.iter().any(|waiting| waiting.request_id == request)
    {
        return Err(ApiError::not_found("sign-in", request));
    }
    daemon.auth.permit(&instance)?;
    let url = params
        .url
        .as_deref()
        .map(crate::guest_browser::validate_url)
        .transpose()?;
    let is_held = pending.iter().any(|waiting| {
        params.url.as_deref() == Some(&waiting.url) && daemon.logins.want_held(waiting.request_id)
    });
    if is_held {
        return Ok(BrowserStatus::stopped(id));
    }
    // A sign-in the app started may take the focus; one any program in Linux asked for (a
    // `/login` in a terminal) is shown without it, so Linux cannot pull the keyboard to itself.
    let page = match (&url, login) {
        (Some(url), Some(request)) if daemon.logins.session_of(request).is_none() => {
            if daemon.logins.is_persons(request) {
                daemon.guest_browser.show_awaited(id, url)
            } else {
                daemon.guest_browser.show_from_guest(id, url)
            }
        }
        _ => daemon.guest_browser.show(id, url.as_ref()),
    };
    if let (Some(url), Some(page)) = (&params.url, page) {
        daemon.logins.page_waits(id, url, login, page);
    }
    for waiting in pending {
        let is_this =
            login == Some(waiting.request_id) || params.url.as_deref() == Some(&waiting.url);
        if is_this && !crate::login::is_manual_sign_in(&waiting.url) {
            daemon
                .logins
                .finish(waiting.request_id, cm_proto::LoginOutcome::Dismissed);
        }
    }
    Ok(BrowserStatus::stopped(id))
}

pub(crate) async fn close(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<BrowserStatus, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    Ok(BrowserStatus::stopped(instance.id))
}

pub(crate) async fn status(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<BrowserStatus, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    Ok(BrowserStatus::stopped(instance.id))
}

/// Google Chrome in an account's Linux has no local services.
pub(crate) fn no_local_services() -> ApiError {
    ApiError::invalid_request(
        "this account's browser is Google Chrome in its Linux, which has no local services",
    )
}

pub(crate) async fn claude_extension(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ClaudeExtensionStatus, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    Ok(ClaudeExtensionStatus {
        instance: instance.id,
        is_installed: false,
    })
}
