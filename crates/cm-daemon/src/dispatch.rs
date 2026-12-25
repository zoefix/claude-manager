//! Routes decoded requests to their handlers. The `reply::<M>` wrapper ties each handler's
//! result type to the method's declared output.

use std::sync::Arc;

use cm_proto::method::{self, Call, DecodeError, Method};
use cm_proto::{ApiError, ClientKind, Request, Response};
use serde_json::Value;

use crate::chat::handlers::{self as chat, ChatConnection};
use crate::chat_host::handlers as chat_host;
use crate::crew::asker::{Asker, asking};
use crate::crew::handlers as crew;
use crate::daemon::Daemon;
use crate::desk_notices::handlers as desk_notices;
use crate::errors::api;
use crate::handlers::{
    auth, browser, codex, components, engine, folders, hardware, instances, instructions, login,
    mcp, preferences, proxies, storage, system, update,
};
use crate::plugins::install::handlers as installs;
use crate::remote::handlers as remote;
use crate::{
    account_archive, app_store, backup, disk_move, feedback, shortcuts, ssh_access, team, voice,
    wallpaper,
};

/// Answers `request` from `caller`, whose hello said it is at `client_version` and whose part
/// in the chat is `chat`.
pub(crate) async fn dispatch(
    daemon: &Arc<Daemon>,
    request: Request,
    caller: remote::Caller,
    client_version: &str,
    chat: &ChatConnection,
) -> Response {
    let outcome = match chat::check_shape(&request.method, &request.params) {
        Err(error) => Err(error),
        Ok(()) => match Call::decode(&request.method, request.params) {
            Ok(call) => {
                let work = run(daemon, call, caller, client_version, chat);
                match caller.client {
                    ClientKind::Cli | ClientKind::Gui => asking(Asker::Person, work).await,
                    // Its host said which plugin it is (`plugins::host`); none said is refused.
                    ClientKind::Plugin => work.await,
                }
            }
            Err(error) => Err(decode_error(error)),
        },
    };
    if let Err(error) = &outcome {
        tracing::debug!(method = %request.method, code = %error.code, "request failed");
    }
    Response::new(request.id, outcome)
}

async fn run(
    daemon: &Arc<Daemon>,
    call: Call,
    caller: remote::Caller,
    client_version: &str,
    connection: &ChatConnection,
) -> Result<Value, ApiError> {
    let client = caller.client;
    match call {
        Call::SystemStatus(()) => reply::<method::SystemStatus>(Ok(system::status(daemon))),
        Call::SystemSnapshot(()) => reply::<method::SystemSnapshot>(system::snapshot(daemon).await),
        Call::SystemShutdown(params) => {
            reply::<method::SystemShutdown>(system::check_shutdown(daemon, &params))
        }
        Call::SystemDoctor(()) => reply::<method::SystemDoctor>(system::doctor(daemon).await),
        Call::SystemDiskUsage(()) => {
            reply::<method::SystemDiskUsage>(system::disk_usage(daemon).await)
        }
        Call::FeedbackPrepare(params) => {
            reply::<method::FeedbackPrepare>(feedback::prepare(daemon, params).await)
        }
        Call::FeedbackAddImage(params) => {
            reply::<method::FeedbackAddImage>(feedback::add_image(daemon, params).await)
        }
        Call::FeedbackRemoveImage(params) => {
            reply::<method::FeedbackRemoveImage>(feedback::remove_image(daemon, params).await)
        }
        Call::FeedbackSubmit(params) => {
            reply::<method::FeedbackSubmit>(feedback::submit(daemon, params).await)
        }
        Call::FeedbackDiscard(params) => {
            reply::<method::FeedbackDiscard>(feedback::discard(daemon, params).await)
        }
        Call::FeedbackClaudeList(()) => {
            reply::<method::FeedbackClaudeList>(daemon.claude_reports.list().await)
        }
        Call::FeedbackClaudeGet(params) => {
            reply::<method::FeedbackClaudeGet>(daemon.claude_reports.get(params).await)
        }
        Call::SharePageList(()) => reply::<method::SharePageList>(daemon.share_pages.list().await),
        Call::SharePageSetEnabled(params) => {
            reply::<method::SharePageSetEnabled>(daemon.share_pages.set_enabled(params).await)
        }
        Call::SharePageSetExpiry(params) => {
            reply::<method::SharePageSetExpiry>(daemon.share_pages.set_expiry(params).await)
        }
        Call::SharePageDelete(params) => {
            reply::<method::SharePageDelete>(daemon.share_pages.delete(params).await)
        }
        call @ (Call::StoreStatusGet(_)
        | Call::StoreCatalogGet(_)
        | Call::StorePluginGet(_)
        | Call::StoreImageGet(_)
        | Call::StoreReleaseNotesGet(_)
        | Call::StoreRatingGet(_)
        | Call::StoreSetRating(_)
        | Call::StoreRemoveRating(_)
        | Call::StoreRatingsGet(_)
        | Call::StoreCommentsGet(_)
        | Call::StoreAddComment(_)
        | Call::StoreRemoveComment(_)
        | Call::StoreLikeComment(_)
        | Call::StoreReport(_)
        | Call::PluginPreviewGet(_)) => app_store::handlers::run(daemon, call).await,
        Call::PluginList(()) => reply::<method::PluginList>(installs::list(daemon).await),
        Call::PluginInstall(params) => {
            reply::<method::PluginInstall>(installs::install(daemon, params).await)
        }
        Call::PluginCancel(params) => {
            reply::<method::PluginCancel>(installs::cancel(daemon, params).await)
        }
        Call::PluginUninstall(params) => {
            reply::<method::PluginUninstall>(installs::uninstall(daemon, params).await)
        }
        Call::PluginRestore(params) => {
            reply::<method::PluginRestore>(installs::restore(daemon, params).await)
        }
        Call::PluginSetEnabled(params) => {
            reply::<method::PluginSetEnabled>(installs::set_enabled(daemon, params).await)
        }
        Call::PluginCheckUpdates(()) => {
            reply::<method::PluginCheckUpdates>(installs::check_updates(daemon).await)
        }
        Call::PluginUpdate(params) => {
            reply::<method::PluginUpdate>(installs::update(daemon, params).await)
        }
        Call::PluginSetAutoUpdate(params) => {
            reply::<method::PluginSetAutoUpdate>(installs::set_auto_update(daemon, params).await)
        }
        Call::PluginSetAccounts(params) => {
            reply::<method::PluginSetAccounts>(installs::set_accounts(daemon, params).await)
        }
        Call::PluginSetFolders(params) => {
            reply::<method::PluginSetFolders>(installs::set_folders(daemon, params).await)
        }
        Call::PluginLogs(params) => {
            reply::<method::PluginLogs>(installs::logs(daemon, params).await)
        }
        Call::PluginIcon(params) => {
            reply::<method::PluginIcon>(installs::icon(daemon, params).await)
        }
        Call::PluginWindowsGet(()) => {
            reply::<method::PluginWindowsGet>(Ok(daemon.plugins.windows().list()))
        }
        Call::PluginWindowClosed(closed) => reply::<method::PluginWindowClosed>(
            crate::plugins::windows::floating_gone(&daemon.plugins, client, &closed),
        ),
        Call::PluginUiFileGet(params) => {
            reply::<method::PluginUiFileGet>(installs::ui_file(daemon, params).await)
        }
        Call::PluginUiCallSend(params) => reply::<method::PluginUiCallSend>(
            crate::plugins::ui::call(&daemon.plugins, params).await,
        ),
        call @ (Call::PluginDevStatus(_)
        | Call::PluginDevSetEnabled(_)
        | Call::PluginDevBuild(_)
        | Call::PluginDevCancel(_)
        | Call::PluginDevInstall(_)
        | Call::PluginDevReload(_)
        | Call::PluginDevSetAutoReload(_)
        | Call::PluginDevRemove(_)
        | Call::PluginDevLogs(_)
        | Call::PluginDevUsage(_)) => crate::plugins::dev::handlers::run(daemon, call).await,
        call @ (Call::PluginGrantsGet(())
        | Call::PluginGrantAnswer(_)
        | Call::PluginGrantEndNow(_)
        | Call::PluginGrantLogGet(_)) => {
            crate::plugins::grants::handlers::run(daemon, caller, call).await
        }
        call @ (Call::PluginDevTool(_)
        | Call::DeveloperApplicationGet(_)
        | Call::DeveloperApply(_)
        | Call::DeveloperKeysGet(_)
        | Call::DeveloperCreateKey(_)
        | Call::DeveloperRevokeKey(_)
        | Call::DeveloperProfileGet(_)
        | Call::DeveloperUpdateProfile(_)
        | Call::DeveloperSetAvatar(_)
        | Call::DeveloperRemoveAvatar(_)) => crate::developer::handlers::run(daemon, call).await,
        Call::SystemReset(params) => {
            let reset = system::reset(daemon, params).await;
            if reset.is_ok() {
                daemon.remote.void(crate::remote::VoidReason::Reset).await;
            }
            reply::<method::SystemReset>(reset)
        }
        Call::EventsSubscribe(_) => Err(ApiError::invalid_request(
            "events.subscribe is handled by the connection",
        )),
        Call::InstanceList(()) => reply::<method::InstanceList>(instances::list(daemon).await),
        Call::InstanceGet(params) => {
            reply::<method::InstanceGet>(instances::get(daemon, params).await)
        }
        Call::InstanceCreate(params) => {
            reply::<method::InstanceCreate>(instances::create(daemon, params).await)
        }
        Call::InstanceUpdate(params) => {
            reply::<method::InstanceUpdate>(instances::update(daemon, params).await)
        }
        Call::InstanceDelete(params) => {
            reply::<method::InstanceDelete>(instances::delete(daemon, params).await)
        }
        Call::InstanceSetAvatar(params) => {
            reply::<method::InstanceSetAvatar>(crate::avatar::set(daemon, params).await)
        }
        Call::InstanceClearAvatar(params) => {
            reply::<method::InstanceClearAvatar>(crate::avatar::clear(daemon, params).await)
        }
        Call::InstanceAvatarGet(params) => {
            reply::<method::InstanceAvatarGet>(crate::avatar::get(daemon, params).await)
        }
        Call::InstanceStart(params) => {
            reply::<method::InstanceStart>(instances::start(daemon, params).await)
        }
        Call::InstanceStop(params) => {
            reply::<method::InstanceStop>(instances::stop(daemon, params).await)
        }
        Call::InstanceRestart(params) => {
            reply::<method::InstanceRestart>(instances::restart(daemon, params).await)
        }
        Call::InstanceStopAll(params) => {
            reply::<method::InstanceStopAll>(instances::stop_all(daemon, params).await)
        }
        Call::InstanceSessions(params) => {
            reply::<method::InstanceSessions>(instances::sessions(daemon, params).await)
        }
        Call::InstanceUsageGet(params) => {
            reply::<method::InstanceUsageGet>(crate::meters::get(daemon, params).await)
        }
        Call::InstanceQuotaGet(params) => {
            reply::<method::InstanceQuotaGet>(instances::quota(daemon, params).await)
        }
        Call::InstanceMoveDisk(params) => {
            reply::<method::InstanceMoveDisk>(disk_move::start(daemon, params).await)
        }
        Call::InstanceMoveDiskCancel(params) => {
            reply::<method::InstanceMoveDiskCancel>(disk_move::cancel(daemon, params).await)
        }
        Call::InstanceMoveDiskBack(params) => {
            reply::<method::InstanceMoveDiskBack>(disk_move::back(daemon, params).await)
        }
        Call::InstanceMoveDiskRemoveOld(params) => {
            reply::<method::InstanceMoveDiskRemoveOld>(disk_move::remove_old(daemon, params).await)
        }
        Call::InstanceMoveDiskKeepOld(params) => {
            reply::<method::InstanceMoveDiskKeepOld>(disk_move::keep_old(daemon, params).await)
        }
        Call::InstructionsGet(params) => {
            reply::<method::InstructionsGet>(instructions::get(daemon, params).await)
        }
        Call::InstructionsSet(params) => {
            reply::<method::InstructionsSet>(instructions::set(daemon, params).await)
        }
        Call::HardwarePresets(()) => reply::<method::HardwarePresets>(hardware::presets()),
        Call::ClaudeLaunchOptions(()) => {
            reply::<method::ClaudeLaunchOptions>(Ok(crate::claude_launch::catalog()))
        }
        Call::ClaudeModelsGet(params) => {
            reply::<method::ClaudeModelsGet>(crate::claude_models::get(daemon, params).await)
        }
        Call::EngineAuthorize(params) => {
            reply::<method::EngineAuthorize>(engine::authorize(daemon, client, params).await)
        }
        Call::EngineSubmitCode(params) => {
            reply::<method::EngineSubmitCode>(engine::submit_code(daemon, client, &params))
        }
        Call::EngineOpenPage(params) => {
            reply::<method::EngineOpenPage>(engine::open_page(daemon, client, params).await)
        }
        Call::EngineCancel(params) => {
            reply::<method::EngineCancel>(engine::cancel(daemon, client, &params))
        }
        Call::EngineRefresh(params) => {
            reply::<method::EngineRefresh>(engine::refresh(daemon, params).await)
        }
        Call::EngineSignOut(params) => {
            reply::<method::EngineSignOut>(engine::sign_out(daemon, client, params).await)
        }
        Call::EngineDeclineOffer(params) => {
            reply::<method::EngineDeclineOffer>(engine::decline_offer(daemon, client, params).await)
        }
        Call::InstanceAddProvider(params) => {
            reply::<method::InstanceAddProvider>(codex::add_provider(daemon, client, params).await)
        }
        Call::InstanceRemoveProvider(params) => reply::<method::InstanceRemoveProvider>(
            codex::remove_provider(daemon, client, params).await,
        ),
        Call::CodexSignInStart(params) => {
            reply::<method::CodexSignInStart>(codex::sign_in(daemon, client, params).await)
        }
        Call::CodexOpenSignInPage(params) => reply::<method::CodexOpenSignInPage>(
            codex::open_sign_in_page(daemon, client, params).await,
        ),
        Call::CodexCancelSignIn(params) => {
            reply::<method::CodexCancelSignIn>(codex::cancel_sign_in(daemon, client, params).await)
        }
        Call::CodexSignOut(params) => {
            reply::<method::CodexSignOut>(codex::sign_out(daemon, client, params).await)
        }
        Call::CodexRefresh(params) => {
            reply::<method::CodexRefresh>(codex::refresh(daemon, client, params).await)
        }
        Call::CodexModelsGet(params) => {
            reply::<method::CodexModelsGet>(codex::models(daemon, client, params).await)
        }
        Call::CodexInstructionsGet(params) => {
            reply::<method::CodexInstructionsGet>(instructions::codex(daemon, client, params).await)
        }
        Call::CodexInstructionsSet(params) => reply::<method::CodexInstructionsSet>(
            instructions::save_codex(daemon, client, params).await,
        ),
        Call::BrowserOpen(params) => {
            reply::<method::BrowserOpen>(browser::open(daemon, params).await)
        }
        Call::BrowserOpenFile(params) => {
            reply::<method::BrowserOpenFile>(crate::guest_browser::open_file(daemon, params).await)
        }
        Call::BrowserClose(params) => {
            reply::<method::BrowserClose>(browser::close(daemon, params).await)
        }
        Call::BrowserStatusGet(params) => {
            reply::<method::BrowserStatusGet>(browser::status(daemon, params).await)
        }
        Call::BrowserClaudeExtension(params) => {
            reply::<method::BrowserClaudeExtension>(browser::claude_extension(daemon, params).await)
        }
        Call::BrowserLocalServicesList(_)
        | Call::BrowserLocalServiceSet(_)
        | Call::BrowserLocalServiceRemove(_) => Err(browser::no_local_services()),
        Call::ProxyList(()) => reply::<method::ProxyList>(proxies::list(daemon).await),
        Call::ProxyCreate(params) => {
            reply::<method::ProxyCreate>(proxies::create(daemon, params).await)
        }
        Call::ProxyUpdate(params) => {
            reply::<method::ProxyUpdate>(proxies::update(daemon, params).await)
        }
        Call::ProxyDelete(params) => {
            reply::<method::ProxyDelete>(proxies::delete(daemon, params).await)
        }
        Call::ProxyTest(params) => {
            reply::<method::ProxyTest>(proxies::test(daemon, params, client).await)
        }
        Call::ProxyRecheck(params) => {
            reply::<method::ProxyRecheck>(proxies::recheck(daemon, params).await)
        }
        Call::ProxyTestDraft(params) => {
            reply::<method::ProxyTestDraft>(proxies::test_draft(daemon, params).await)
        }
        Call::ProxyParseLink(params) => {
            reply::<method::ProxyParseLink>(proxies::parse_link(params))
        }
        Call::FolderList(()) => reply::<method::FolderList>(folders::list(daemon).await),
        Call::FolderAdd(params) => {
            let sharer = folders::Sharer::of(client);
            reply::<method::FolderAdd>(folders::add(daemon, params, sharer).await)
        }
        Call::FolderSetAccess(params) => {
            let sharer = folders::Sharer::of(client);
            reply::<method::FolderSetAccess>(folders::set_access(daemon, params, sharer).await)
        }
        Call::FolderSetReadOnly(params) => {
            let sharer = folders::Sharer::of(client);
            reply::<method::FolderSetReadOnly>(folders::set_read_only(daemon, params, sharer).await)
        }
        Call::FolderRemove(params) => {
            reply::<method::FolderRemove>(folders::remove(daemon, params).await)
        }
        Call::FolderRefresh(params) => {
            reply::<method::FolderRefresh>(folders::refresh(daemon, params).await)
        }
        Call::FolderCheck(params) => {
            reply::<method::FolderCheck>(folders::check(daemon, params).await)
        }
        Call::FolderWorkspace(params) => {
            reply::<method::FolderWorkspace>(folders::workspace(daemon, params).await)
        }
        Call::PrefsGet(()) => reply::<method::PrefsGet>(Ok(preferences::get(daemon))),
        Call::PrefsUpdate(params) => {
            reply::<method::PrefsUpdate>(preferences::update(daemon, params).await)
        }
        Call::CrossAccountSetConsent(params) => reply::<method::CrossAccountSetConsent>(
            crate::cross_account::set_consent(daemon, params, client).await,
        ),
        Call::WallpaperBeginUpload(params) => {
            reply::<method::WallpaperBeginUpload>(wallpaper::begin_upload(daemon, params))
        }
        Call::WallpaperUploadChunk(params) => {
            reply::<method::WallpaperUploadChunk>(wallpaper::upload_chunk(daemon, params).await)
        }
        Call::WallpaperSet(params) => {
            reply::<method::WallpaperSet>(wallpaper::set(daemon, params).await)
        }
        Call::WallpaperClear(()) => reply::<method::WallpaperClear>(wallpaper::clear(daemon).await),
        Call::WallpaperGet(params) => {
            reply::<method::WallpaperGet>(wallpaper::get(daemon, params).await)
        }
        Call::ShortcutsStatus(()) => {
            reply::<method::ShortcutsStatus>(shortcuts::status(daemon).await)
        }
        Call::ShortcutsInstall(params) => {
            reply::<method::ShortcutsInstall>(shortcuts::install(daemon, params).await)
        }
        Call::ShortcutsUninstall(()) => {
            reply::<method::ShortcutsUninstall>(shortcuts::uninstall(daemon).await)
        }
        Call::DiskLocationList(()) => {
            reply::<method::DiskLocationList>(storage::list(daemon).await)
        }
        Call::DiskLocationCheck(params) => {
            reply::<method::DiskLocationCheck>(storage::check(daemon, params).await)
        }
        Call::DiskLocationRecheck(()) => {
            reply::<method::DiskLocationRecheck>(storage::recheck(daemon).await)
        }
        Call::DiskLocationSetDefault(params) => {
            reply::<method::DiskLocationSetDefault>(storage::set_default(daemon, params).await)
        }
        Call::DiskLocationRelocate(params) => {
            reply::<method::DiskLocationRelocate>(storage::relocate(daemon, params).await)
        }
        Call::AccountArchiveCreate(params) => reply::<method::AccountArchiveCreate>(
            account_archive::create(Arc::clone(daemon), params).await,
        ),
        Call::AccountArchiveInspect(params) => {
            reply::<method::AccountArchiveInspect>(account_archive::inspect(daemon, params).await)
        }
        Call::AccountArchiveImport(params) => reply::<method::AccountArchiveImport>(
            account_archive::import(Arc::clone(daemon), params).await,
        ),
        Call::AccountArchiveCancel(params) => {
            reply::<method::AccountArchiveCancel>(account_archive::cancel(&params))
        }
        Call::BackupCreate(params) => {
            reply::<method::BackupCreate>(backup::create(daemon, params).await)
        }
        Call::BackupInspect(params) => {
            reply::<method::BackupInspect>(backup::inspect(params).await)
        }
        Call::BackupRestore(params) => {
            reply::<method::BackupRestore>(backup::restore(daemon, params).await)
        }
        Call::ComponentsList(()) => reply::<method::ComponentsList>(components::list(daemon).await),
        Call::ComponentsInstall(params) => {
            reply::<method::ComponentsInstall>(components::install(daemon, params).await)
        }
        Call::ComponentsCancel(params) => {
            reply::<method::ComponentsCancel>(components::cancel(daemon, params).await)
        }
        Call::ComponentsRemove(params) => {
            reply::<method::ComponentsRemove>(components::remove(daemon, params).await)
        }
        Call::AuthStatusGet(()) => reply::<method::AuthStatusGet>(auth::status(daemon).await),
        Call::AuthSignInOptions(()) => {
            reply::<method::AuthSignInOptions>(auth::sign_in_options(daemon).await)
        }
        Call::AuthSendCode(params) => {
            reply::<method::AuthSendCode>(auth::send_code(daemon, params).await)
        }
        Call::AuthRegister(params) => {
            reply::<method::AuthRegister>(auth::register(daemon, params).await)
        }
        Call::AuthLogin(params) => reply::<method::AuthLogin>(auth::login(daemon, params).await),
        Call::AuthLogout(()) => {
            // The phones hear it from this computer before the server closes the relay.
            daemon.remote.before_sign_out().await;
            reply::<method::AuthLogout>(auth::logout(daemon).await)
        }
        Call::AuthStartWebSignIn(params) => {
            reply::<method::AuthStartWebSignIn>(auth::start_web_sign_in(daemon, params).await)
        }
        Call::AuthCancelWebSignIn(()) => {
            reply::<method::AuthCancelWebSignIn>(auth::cancel_web_sign_in(daemon))
        }
        Call::AuthPasskeys(()) => reply::<method::AuthPasskeys>(auth::passkeys(daemon).await),
        Call::AuthRemovePasskey(params) => {
            reply::<method::AuthRemovePasskey>(auth::remove_passkey(daemon, params).await)
        }
        Call::AuthAddPasskey(()) => {
            reply::<method::AuthAddPasskey>(auth::add_passkey(daemon).await)
        }
        Call::AuthIdentities(()) => reply::<method::AuthIdentities>(auth::identities(daemon).await),
        Call::ProfileUpdate(params) => {
            reply::<method::ProfileUpdate>(auth::update_profile(daemon, params).await)
        }
        Call::ProfileSetAvatar(params) => {
            reply::<method::ProfileSetAvatar>(auth::set_avatar(daemon, params).await)
        }
        Call::ProfileRemoveAvatar(()) => {
            reply::<method::ProfileRemoveAvatar>(auth::remove_avatar(daemon).await)
        }
        Call::UpdateStatusGet(()) => reply::<method::UpdateStatusGet>(Ok(update::status(daemon))),
        Call::UpdateCheck(()) => reply::<method::UpdateCheck>(Ok(update::check(daemon).await)),
        Call::UpdateDownload(()) => reply::<method::UpdateDownload>(update::download(daemon)),
        Call::UpdateFileGet(()) => reply::<method::UpdateFileGet>(update::file(daemon).await),
        Call::UpdateWithoutPatch(()) => {
            reply::<method::UpdateWithoutPatch>(update::without_patch(daemon))
        }
        Call::LoginDismiss(params) => reply::<method::LoginDismiss>(login::dismiss(daemon, params)),
        Call::GuardList(()) => reply::<method::GuardList>(crate::guard::list(daemon).await),
        Call::GuardRestore(params) => {
            reply::<method::GuardRestore>(crate::guard::restore(daemon, params).await)
        }
        Call::PortList(()) => reply::<method::PortList>(crate::port_forward::list(daemon).await),
        Call::PortInterfaces(()) => {
            reply::<method::PortInterfaces>(crate::port_forward::interfaces().await)
        }
        Call::PortAdd(params) => {
            reply::<method::PortAdd>(crate::port_forward::add(daemon, params).await)
        }
        Call::PortUpdate(params) => {
            reply::<method::PortUpdate>(crate::port_forward::update(daemon, params).await)
        }
        Call::PortRemove(params) => {
            reply::<method::PortRemove>(crate::port_forward::remove(daemon, params).await)
        }
        Call::SshList(()) => reply::<method::SshList>(ssh_access::list(daemon).await),
        Call::SshEnable(params) => {
            reply::<method::SshEnable>(ssh_access::enable(daemon, params).await)
        }
        Call::SshDisable(params) => {
            reply::<method::SshDisable>(ssh_access::disable(daemon, params).await)
        }
        Call::SshTest(params) => reply::<method::SshTest>(ssh_access::test(daemon, params).await),
        Call::McpList(()) => reply::<method::McpList>(mcp::list(daemon).await),
        Call::McpSetEnabled(params) => {
            reply::<method::McpSetEnabled>(mcp::set_enabled(daemon, params).await)
        }
        Call::McpAdd(params) => reply::<method::McpAdd>(mcp::add(daemon, params).await),
        Call::McpRemove(params) => reply::<method::McpRemove>(mcp::remove(daemon, params).await),
        Call::HostStatus(()) => reply::<method::HostStatus>(mcp::host_status(daemon).await),
        Call::ConversationsInUse(params) => {
            reply::<method::ConversationsInUse>(crate::conversations::in_use(daemon, params).await)
        }
        Call::ConversationsOrigins(params) => reply::<method::ConversationsOrigins>(
            crate::conversations::origins(daemon, params).await,
        ),
        Call::ConversationsStatus(()) => {
            reply::<method::ConversationsStatus>(crate::conversations::status(daemon).await)
        }
        Call::ConversationsLabels(params) => {
            reply::<method::ConversationsLabels>(crate::conversations::labels(daemon, params).await)
        }
        Call::ConversationsRename(params) => {
            reply::<method::ConversationsRename>(crate::conversations::rename(daemon, params).await)
        }
        Call::ConversationsPin(params) => {
            reply::<method::ConversationsPin>(crate::conversations::pin(daemon, params).await)
        }
        Call::ConversationsDelete(params) => {
            reply::<method::ConversationsDelete>(crate::conversations::delete(daemon, params).await)
        }
        Call::ConversationsContinueInDesktop(params) => {
            reply::<method::ConversationsContinueInDesktop>(
                crate::conversations::continue_in_desktop(daemon, params).await,
            )
        }
        Call::ConversationsIndex(params) => {
            reply::<method::ConversationsIndex>(crate::conversations::index(daemon, params).await)
        }
        Call::ConversationsArrangeProjects(params) => {
            reply::<method::ConversationsArrangeProjects>(
                crate::conversations::arrange_projects(daemon, params).await,
            )
        }
        Call::ConversationsLink(params) => {
            reply::<method::ConversationsLink>(crate::conversations::link(daemon, params).await)
        }
        Call::TeamAgents(()) => reply::<method::TeamAgents>(team::agents(daemon).await),
        Call::TeamDetectAgents(()) => {
            reply::<method::TeamDetectAgents>(Ok(team::detect_agents(daemon).await))
        }
        Call::TeamAgentCatalog(()) => reply::<method::TeamAgentCatalog>(Ok(team::agent_catalog())),
        Call::TeamAddAgent(params) => {
            reply::<method::TeamAddAgent>(team::add_agent(daemon, params).await)
        }
        Call::TeamUpdateAgent(params) => {
            reply::<method::TeamUpdateAgent>(team::update_agent(daemon, params).await)
        }
        Call::TeamRemoveAgent(params) => {
            reply::<method::TeamRemoveAgent>(team::remove_agent(daemon, params).await)
        }
        Call::TeamCheckAgent(params) => {
            reply::<method::TeamCheckAgent>(team::check_agent(daemon, params).await)
        }
        Call::TeamAgentOptions(params) => {
            reply::<method::TeamAgentOptions>(team::agent_options(daemon, params).await)
        }
        Call::CrewProjects(()) => reply::<method::CrewProjects>(crew::projects(daemon).await),
        Call::CrewCreateProject(params) => {
            reply::<method::CrewCreateProject>(crew::create_project(daemon, params).await)
        }
        Call::CrewUpdateProject(params) => {
            reply::<method::CrewUpdateProject>(crew::update_project(daemon, params).await)
        }
        Call::CrewDeleteProject(params) => {
            reply::<method::CrewDeleteProject>(crew::delete_project(daemon, params).await)
        }
        Call::CrewAddMember(params) => {
            reply::<method::CrewAddMember>(crew::add_member(daemon, params).await)
        }
        Call::CrewUpdateMember(params) => {
            reply::<method::CrewUpdateMember>(crew::update_member(daemon, params).await)
        }
        Call::CrewRemoveMember(params) => {
            reply::<method::CrewRemoveMember>(crew::remove_member(daemon, params).await)
        }
        Call::CrewMoveMember(params) => {
            reply::<method::CrewMoveMember>(crew::move_member(daemon, params).await)
        }
        Call::CrewHoldMember(params) => {
            reply::<method::CrewHoldMember>(crew::hold_member(daemon, params).await)
        }
        Call::CrewSetMemberImage(params) => {
            reply::<method::CrewSetMemberImage>(crew::set_member_image(daemon, params).await)
        }
        Call::CrewMemberImage(params) => {
            reply::<method::CrewMemberImage>(crew::member_image(daemon, params).await)
        }
        Call::CrewHandbookGet(params) => {
            reply::<method::CrewHandbookGet>(crew::handbook(daemon, params).await)
        }
        Call::CrewGiveFolder(params) => {
            reply::<method::CrewGiveFolder>(crew::give_folder(daemon, params).await)
        }
        Call::CrewSetHandbook(params) => {
            reply::<method::CrewSetHandbook>(crew::set_handbook(daemon, params).await)
        }
        Call::CrewWorkers(()) => reply::<method::CrewWorkers>(crew::workers(daemon).await),
        Call::CrewEndRest(params) => {
            reply::<method::CrewEndRest>(crew::end_rest(daemon, params).await)
        }
        Call::CrewGoals(params) => reply::<method::CrewGoals>(crew::goals(daemon, params).await),
        Call::CrewStartGoal(params) => {
            reply::<method::CrewStartGoal>(crew::start_goal(daemon, params).await)
        }
        Call::CrewOpenGoal(params) => {
            reply::<method::CrewOpenGoal>(crew::open_goal(daemon, params).await)
        }
        Call::CrewSendGoal(params) => {
            reply::<method::CrewSendGoal>(crew::send_goal(daemon, params).await)
        }
        Call::CrewUpdateGoal(params) => {
            reply::<method::CrewUpdateGoal>(crew::update_goal(daemon, params).await)
        }
        Call::CrewBranchesGet(params) => {
            reply::<method::CrewBranchesGet>(crew::branches(daemon, params).await)
        }
        Call::CrewStopGoal(params) => {
            reply::<method::CrewStopGoal>(crew::stop_goal(daemon, params).await)
        }
        Call::CrewLandGoal(params) => {
            reply::<method::CrewLandGoal>(crew::land_goal(daemon, params).await)
        }
        Call::CrewDismissLanding(params) => {
            reply::<method::CrewDismissLanding>(crew::dismiss_landing(daemon, params).await)
        }
        Call::CrewTasks(params) => reply::<method::CrewTasks>(crew::tasks(daemon, params).await),
        Call::CrewTaskDetailGet(params) => {
            reply::<method::CrewTaskDetailGet>(crew::task_detail(daemon, params).await)
        }
        Call::CrewOldWorktreesGet(params) => {
            reply::<method::CrewOldWorktreesGet>(crew::old_worktrees(daemon, params).await)
        }
        Call::CrewCleanOldWorktrees(params) => {
            reply::<method::CrewCleanOldWorktrees>(crew::clean_old_worktrees(daemon, params).await)
        }
        Call::CrewTranscript(params) => {
            reply::<method::CrewTranscript>(crew::transcript(daemon, params).await)
        }
        Call::CrewAddImage(params) => {
            reply::<method::CrewAddImage>(crew::add_image(daemon, params).await)
        }
        Call::CrewSend(params) => reply::<method::CrewSend>(crew::send(daemon, params).await),
        Call::CrewAnswer(params) => reply::<method::CrewAnswer>(crew::answer(daemon, params).await),
        Call::CrewStopTask(params) => {
            reply::<method::CrewStopTask>(crew::stop_task(daemon, params).await)
        }
        Call::CrewMoveTask(params) => {
            reply::<method::CrewMoveTask>(crew::move_task(daemon, params).await)
        }
        Call::CrewMergeTasks(params) => {
            reply::<method::CrewMergeTasks>(crew::merge_tasks(daemon, params).await)
        }
        Call::CrewCloseTask(params) => {
            reply::<method::CrewCloseTask>(crew::close_task(daemon, params).await)
        }
        Call::CrewLineups(params) => {
            reply::<method::CrewLineups>(crew::lineups(daemon, params).await)
        }
        Call::CrewApplyLineup(params) => {
            reply::<method::CrewApplyLineup>(crew::apply_lineup(daemon, params).await)
        }
        Call::CrewDismissLineup(params) => {
            reply::<method::CrewDismissLineup>(crew::dismiss_lineup(daemon, params).await)
        }
        Call::CrewPauseAll(()) => reply::<method::CrewPauseAll>(crew::pause_all(daemon).await),
        Call::CrewResumeAll(()) => reply::<method::CrewResumeAll>(crew::resume_all(daemon).await),
        Call::CrewPauseStateGet(()) => {
            reply::<method::CrewPauseStateGet>(crew::pause_state(daemon).await)
        }
        Call::CrewInboxGet(params) => {
            reply::<method::CrewInboxGet>(crew::inbox(daemon, params).await)
        }
        Call::CrewDigestGet(params) => {
            reply::<method::CrewDigestGet>(crew::digest(daemon, params).await)
        }
        Call::CrewFlowGet(params) => reply::<method::CrewFlowGet>(crew::flow(daemon, params).await),
        Call::CrewBoardGet(params) => {
            reply::<method::CrewBoardGet>(crew::board(daemon, params).await)
        }
        Call::CrewThreadGet(params) => {
            reply::<method::CrewThreadGet>(crew::thread(daemon, params).await)
        }
        Call::CrewBoardPost(params) => {
            reply::<method::CrewBoardPost>(crew::board_post(daemon, params).await)
        }
        Call::CrewBoardSettle(params) => {
            reply::<method::CrewBoardSettle>(crew::board_settle(daemon, params).await)
        }
        Call::CrewBoardWake(params) => {
            reply::<method::CrewBoardWake>(crew::board_wake(daemon, params).await)
        }
        Call::CrewBatchRun(params) => {
            reply::<method::CrewBatchRun>(crew::batch(daemon, params).await)
        }
        Call::CrewForkTask(params) => {
            reply::<method::CrewForkTask>(crew::fork_task(daemon, params).await)
        }
        Call::CrewTaskDiffGet(params) => {
            reply::<method::CrewTaskDiffGet>(crew::task_diff(daemon, params).await)
        }
        Call::CrewChangeHandIn(params) => {
            reply::<method::CrewChangeHandIn>(crew::change_hand_in(daemon, params).await)
        }
        Call::CrewWorktreesGet(params) => {
            reply::<method::CrewWorktreesGet>(crew::worktrees(daemon, params).await)
        }
        Call::CrewRemoveWorktree(params) => {
            reply::<method::CrewRemoveWorktree>(crew::remove_worktree(daemon, params).await)
        }
        Call::CrewClearClosedWorktrees(params) => reply::<method::CrewClearClosedWorktrees>(
            crew::clear_closed_worktrees(daemon, params).await,
        ),
        Call::CrewWatches(params) => {
            reply::<method::CrewWatches>(crew::watches(daemon, params).await)
        }
        Call::CrewCancelWatch(params) => {
            reply::<method::CrewCancelWatch>(crew::cancel_watch(daemon, params).await)
        }
        Call::CrewJobs(params) => reply::<method::CrewJobs>(crew::jobs(daemon, params).await),
        Call::CrewStopJob(params) => {
            reply::<method::CrewStopJob>(crew::stop_job(daemon, params).await)
        }
        Call::CrewMachinesGet(params) => {
            reply::<method::CrewMachinesGet>(crew::machines(daemon, params).await)
        }
        Call::CrewDashboardGet(params) => {
            reply::<method::CrewDashboardGet>(crew::dashboard(daemon, params).await)
        }
        Call::CrewHandoverGet(params) => {
            reply::<method::CrewHandoverGet>(crew::handover(daemon, params).await)
        }
        Call::CrewAnswerAsk(params) => {
            reply::<method::CrewAnswerAsk>(crew::answer_ask(daemon, params).await)
        }
        Call::CrewDismissAsk(params) => {
            reply::<method::CrewDismissAsk>(crew::dismiss_ask(daemon, params).await)
        }
        Call::CrewDecisionsGet(params) => {
            reply::<method::CrewDecisionsGet>(crew::decisions(daemon, params).await)
        }
        Call::CrewApproveCommand(params) => {
            reply::<method::CrewApproveCommand>(crew::approve(daemon, params).await)
        }
        Call::CrewApproveCommands(params) => {
            reply::<method::CrewApproveCommands>(crew::approve_many(daemon, params).await)
        }
        Call::CrewCommandScriptGet(params) => {
            reply::<method::CrewCommandScriptGet>(crew::command_script(daemon, params).await)
        }
        Call::CrewDecideRule(params) => {
            reply::<method::CrewDecideRule>(crew::decide_rule(daemon, params).await)
        }
        Call::CrewRuleHitsGet(params) => {
            reply::<method::CrewRuleHitsGet>(crew::rule_hits(daemon, params).await)
        }
        Call::CrewSendBack(params) => {
            reply::<method::CrewSendBack>(crew::send_back(daemon, params).await)
        }
        Call::HostStop(()) => reply::<method::HostStop>(mcp::host_stop(daemon)),
        Call::HostUsageGet(()) => reply::<method::HostUsageGet>(crew::host_usage(daemon).await),
        Call::SshServerList(()) => reply::<method::SshServerList>(daemon.ssh_servers.list().await),
        Call::SshServerAdd(params) => {
            reply::<method::SshServerAdd>(daemon.ssh_servers.add(params).await)
        }
        Call::SshServerUpdate(params) => {
            reply::<method::SshServerUpdate>(daemon.ssh_servers.update(params).await)
        }
        Call::SshServerRemove(params) => {
            reply::<method::SshServerRemove>(daemon.ssh_servers.remove(params.server).await)
        }
        Call::SshServerSetAccess(params) => {
            reply::<method::SshServerSetAccess>(daemon.ssh_servers.set_access(params, client).await)
        }
        Call::SshServerTest(params) => {
            reply::<method::SshServerTest>(daemon.ssh_servers.test(params).await)
        }
        Call::SshServerInstallKey(params) => {
            reply::<method::SshServerInstallKey>(daemon.ssh_servers.install_key(params).await)
        }
        Call::SshServerScanConfig(()) => {
            reply::<method::SshServerScanConfig>(daemon.ssh_servers.scan_config().await)
        }
        Call::SshServerImport(params) => {
            reply::<method::SshServerImport>(daemon.ssh_servers.import(params).await)
        }
        Call::SshServerActivityList(()) => {
            reply::<method::SshServerActivityList>(daemon.ssh_servers.activity().await)
        }
        Call::SshServerCloseForward(params) => {
            reply::<method::SshServerCloseForward>(daemon.ssh_servers.close_forward(&params.id))
        }
        Call::ChatHostList(params) => {
            reply::<method::ChatHostList>(chat_host::list(daemon, params).await)
        }
        Call::ChatHostCreate(params) => {
            reply::<method::ChatHostCreate>(chat_host::create(daemon, params, client_version).await)
        }
        Call::ChatHostUpdate(params) => {
            reply::<method::ChatHostUpdate>(chat_host::update(daemon, params).await)
        }
        Call::ChatHostEnd(params) => {
            reply::<method::ChatHostEnd>(chat_host::end(daemon, params).await)
        }
        Call::ChatHostPutImage(params) => {
            reply::<method::ChatHostPutImage>(chat_host::put_image(daemon, params).await)
        }
        Call::ChatHostImageGet(params) => {
            reply::<method::ChatHostImageGet>(chat_host::image(daemon, params).await)
        }
        Call::ChatHostDropImage(params) => {
            reply::<method::ChatHostDropImage>(chat_host::drop_image(daemon, params).await)
        }
        Call::RemoteStatusGet(()) => reply::<method::RemoteStatusGet>(remote::status(daemon).await),
        Call::RemoteSetEnabled(params) => {
            reply::<method::RemoteSetEnabled>(remote::set_enabled(daemon, params, client).await)
        }
        Call::RemoteReconnect(()) => {
            reply::<method::RemoteReconnect>(remote::reconnect(daemon).await)
        }
        Call::RemotePairBegin(()) => {
            reply::<method::RemotePairBegin>(remote::pair_begin(daemon, caller).await)
        }
        Call::RemotePairCancel(()) => {
            reply::<method::RemotePairCancel>(remote::pair_cancel(daemon, client).await)
        }
        Call::RemotePairAnswer(params) => {
            reply::<method::RemotePairAnswer>(remote::pair_answer(daemon, params, caller).await)
        }
        Call::RemotePhoneSet(params) => {
            reply::<method::RemotePhoneSet>(remote::phone_set(daemon, params, client).await)
        }
        Call::RemotePhoneRemove(params) => {
            reply::<method::RemotePhoneRemove>(remote::phone_remove(daemon, params, client).await)
        }
        Call::RemoteNoticeDismiss(params) => reply::<method::RemoteNoticeDismiss>(
            remote::notice_dismiss(daemon, params, client).await,
        ),
        Call::RemotePhoneSignOut(params) => reply::<method::RemotePhoneSignOut>(
            remote::phone_sign_out(daemon, params, client).await,
        ),
        Call::RemotePhoneTerminalEnd(params) => reply::<method::RemotePhoneTerminalEnd>(
            remote::phone_terminal_end(daemon, params, client).await,
        ),
        Call::DeskNoticeList(()) => reply::<method::DeskNoticeList>(Ok(desk_notices::list(daemon))),
        Call::DeskNoticeDismiss(params) => {
            reply::<method::DeskNoticeDismiss>(desk_notices::dismiss(daemon, params).await)
        }
        Call::DeskNoticeSetQuiet(params) => {
            reply::<method::DeskNoticeSetQuiet>(desk_notices::set_quiet(daemon, params).await)
        }
        Call::DeskNoticeSetSight(params) => reply::<method::DeskNoticeSetSight>(
            desk_notices::set_sight(daemon, caller.connection, params),
        ),
        Call::RemoteActivityList(params) => {
            reply::<method::RemoteActivityList>(remote::activity(daemon, params).await)
        }
        Call::ChatGreet(params) => reply::<method::ChatGreet>(Ok(chat::hello(connection, params))),
        Call::ChatList(params) => reply::<method::ChatList>(chat::list(daemon, params).await),
        Call::ChatItems(params) => {
            reply::<method::ChatItems>(chat::items(daemon, connection, params).await)
        }
        Call::ChatItemText(params) => {
            reply::<method::ChatItemText>(chat::item_text(daemon, connection, params).await)
        }
        Call::ChatImageGet(params) => {
            reply::<method::ChatImageGet>(chat::image(daemon, params).await)
        }
        Call::ChatAddImage(params) => {
            reply::<method::ChatAddImage>(chat::add_image(daemon, connection, &params))
        }
        Call::ChatAddFile(params) => {
            reply::<method::ChatAddFile>(chat::add_file(daemon, connection, params).await)
        }
        Call::ChatStart(params) => {
            reply::<method::ChatStart>(chat::start(daemon, connection, params).await)
        }
        Call::ChatCommandSend(params) => {
            reply::<method::ChatCommandSend>(chat::command(daemon, connection, params).await)
        }
        Call::ChatSeen(params) => reply::<method::ChatSeen>(chat::seen(daemon, params).await),
        Call::ChatEnd(params) => {
            reply::<method::ChatEnd>(chat::end(daemon, connection, params).await)
        }
        Call::ChatDesktopGet(params) => {
            reply::<method::ChatDesktopGet>(chat::desktop(daemon, connection, params).await)
        }
        Call::ChatDesktopCommandSend(params) => reply::<method::ChatDesktopCommandSend>(
            chat::desktop_command(daemon, connection, params).await,
        ),
        Call::ChatAsk(params) => {
            reply::<method::ChatAsk>(chat::ask(daemon, connection, params).await)
        }
        Call::ChatSendStateGet(params) => {
            reply::<method::ChatSendStateGet>(chat::send_state(daemon, connection, params).await)
        }
        Call::ChatSubSessionModelsGet(params) => reply::<method::ChatSubSessionModelsGet>(
            chat::sub_session_models(daemon, connection, params).await,
        ),
        Call::ChatSubSessionsSwitch(params) => reply::<method::ChatSubSessionsSwitch>(
            chat::switch_sub_sessions(daemon, connection, params).await,
        ),
        Call::ChatRunningTasksGet(params) => {
            reply::<method::ChatRunningTasksGet>(chat::running_tasks(daemon, connection, &params))
        }
        Call::ChatPromptHistoryGet(params) => reply::<method::ChatPromptHistoryGet>(
            chat::prompt_history(daemon, connection, params).await,
        ),
        Call::VoiceStartSession(params) => {
            reply::<method::VoiceStartSession>(voice::start(daemon, params).await)
        }
        Call::VoiceAudioChunk(params) => {
            reply::<method::VoiceAudioChunk>(voice::audio(daemon, params))
        }
        Call::VoiceFinish(params) => {
            reply::<method::VoiceFinish>(voice::finish(daemon, params).await)
        }
        Call::VoiceCancel(params) => {
            voice::cancel(daemon, &params);
            reply::<method::VoiceCancel>(Ok(()))
        }
        Call::VoicePolish(params) => {
            reply::<method::VoicePolish>(voice::polish(daemon, params).await)
        }
        Call::VoiceTestPart(params) => {
            reply::<method::VoiceTestPart>(Ok(voice::test(daemon, params).await))
        }
        Call::VoiceStatusGet(()) => reply::<method::VoiceStatusGet>(voice::status(daemon).await),
        Call::VoiceModelsList(params) => {
            reply::<method::VoiceModelsList>(voice::models(daemon, params).await)
        }
        Call::VoiceSetKey(params) => {
            reply::<method::VoiceSetKey>(voice::set_key(daemon, params).await)
        }
    }
}

fn reply<M: Method>(result: Result<M::Output, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(result?).map_err(api)
}

pub(crate) fn decode_error(error: DecodeError) -> ApiError {
    match error {
        DecodeError::UnknownMethod(method) => {
            ApiError::invalid_request(format!("unknown method {method:?}"))
                .with_param("method", method)
        }
        DecodeError::Params { method, source } => {
            ApiError::invalid_request(format!("invalid parameters for {method}: {source}"))
                .with_param("method", method)
        }
    }
}
