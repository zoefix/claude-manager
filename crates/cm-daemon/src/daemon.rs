use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cm_model::{Language, Preferences, Profile};
use cm_platform::{FolderRules, Paths, SecretStore, system_locale};
use cm_proto::{InstanceState, RuntimeKind};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::components::Components;
use crate::events::EventBus;
use crate::guard::GitGuard;
use crate::instance::InstanceRegistry;
use crate::logging::LogFeed;
use crate::login::Logins;
use crate::mcp::McpHost;
use crate::options::Endpoints;
use crate::program::ProgramFile;
use crate::shortcuts::Shortcuts;
use crate::store_handle::StoreHandle;

/// State shared by every connection and handler.
pub(crate) struct Daemon {
    pub(crate) paths: Paths,
    pub(crate) store: StoreHandle,
    pub(crate) events: EventBus,
    pub(crate) instances: InstanceRegistry,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) rules: FolderRules,
    /// The folders outside the data folder that hold accounts' Linux disks.
    pub(crate) disk_locations: Arc<crate::disk_locations::DiskLocations>,
    /// The moves of accounts' disks to other places.
    pub(crate) disk_moves: crate::disk_move::DiskMoves,
    pub(crate) runtime: RuntimeKind,
    pub(crate) preferences: watch::Sender<Preferences>,
    pub(crate) logs: LogFeed,
    pub(crate) shortcuts: Shortcuts,
    pub(crate) components: Arc<Components>,
    pub(crate) logins: Arc<Logins>,
    pub(crate) engine_places: Arc<crate::engines::Places>,
    /// Signing Claude Code in to an engine's account (`crate::engines::authorize`).
    pub(crate) authorizations: Arc<crate::engines::Authorizations>,
    /// What the app asks about sign-ins of the accounts' Claude Desktop.
    pub(crate) engine_offers: Arc<crate::engines::Offers>,
    /// The models and efforts each account's Claude Code offers.
    pub(crate) claude_models: crate::claude_models::ClaudeLists,
    /// Each account's Codex.
    pub(crate) codex: Arc<crate::codex::Accounts>,
    pub(crate) endpoints: Endpoints,
    /// The Claude Manager sign-in.
    pub(crate) auth: Arc<crate::auth::Auth>,
    /// Releases of the app: checks, downloads, verification.
    pub(crate) updates: Arc<crate::update::Updates>,
    /// `None` when the git guard could not start.
    pub(crate) guard: Option<Arc<GitGuard>>,
    pub(crate) mcp: Arc<McpHost>,
    /// The agents on this computer, the accounts' usage, and what the crew runs on.
    pub(crate) team: Arc<crate::team::Team>,
    /// 協作 (`docs/crew.md`).
    pub(crate) crew: Arc<crate::crew::Crew>,
    /// Its goals' conversations, once the daemon is up.
    pub(crate) crew_leads: std::sync::OnceLock<Arc<crate::crew::lead::Leads>>,
    /// Whose conversations the person agreed may go on under another sign-in of their
    /// organization (`chat::session_owner`); unset, nobody's.
    pub(crate) session_consent: std::sync::OnceLock<Arc<dyn crate::chat::session_owner::Consent>>,
    /// Chat tabs whose programs the daemon keeps running for the app.
    pub(crate) chat_hosts: Arc<crate::chat_host::ChatHosts>,
    /// The member's phones, through the relay server.
    pub(crate) remote: crate::remote::Remote,
    /// The accounts as the phones' overview shows them.
    pub(crate) remote_accounts: Arc<crate::remote::accounts::DaemonAccounts>,
    /// The conversations' terminals phones have open.
    pub(crate) phone_terminals: Arc<crate::remote::api::terminal::Room>,
    /// The conversations the daemon runs itself, for the app's windows and the phones.
    pub(crate) chat: Arc<crate::chat::ChatService>,
    /// What the accounts' lists call their conversations.
    pub(crate) chat_titles: Arc<crate::remote::list::names::ChatTitles>,
    /// What the app's own notice window is to show.
    pub(crate) notice_window: Arc<crate::desk_notices::NoticeWindow>,
    chat_archive: Arc<crate::chat::DaemonArchive>,
    /// How long since someone used the computer, for notifications (simulated without Linux).
    #[cfg_attr(
        not(all(feature = "fake", unix)),
        allow(dead_code, reason = "tests of the fake build set it")
    )]
    pub(crate) desk_input: Arc<crate::remote::push::desk::DeskInput>,
    pub(crate) ports: crate::port_forward::PortForwards,
    /// SSH access from this computer's own `ssh` to the accounts it is turned on for.
    pub(crate) ssh: crate::ssh_access::LocalSsh,
    /// SSH servers the user registered, for the accounts' Claude and the app's terminals.
    pub(crate) ssh_servers: Arc<crate::ssh_servers::SshServers>,
    /// Reports of team-managed seats to the account server.
    pub(crate) monitoring: crate::monitoring::Monitoring,
    /// Bug reports being written.
    pub(crate) feedback: crate::feedback::Drafts,
    /// Reports the accounts' Claude sent by itself, and its limits.
    pub(crate) claude_reports: Arc<crate::feedback::ClaudeReports>,
    /// Pages the accounts' Claude publishes on the share server.
    pub(crate) share_pages: Arc<crate::share_pages::SharePages>,
    /// The plugin store: what the app shows of it, signed packages, the blocklist and install
    /// reports (`docs/app-store.md`).
    pub(crate) app_store: Arc<crate::app_store::AppStore>,
    /// The plugins that run, their channels and the gate between them and the daemon
    /// (`docs/plugins.md`).
    pub(crate) plugins: Arc<crate::plugins::Plugins>,
    /// Installing, updating and removing the store's plugins; set once the daemon is up.
    pub(crate) plugin_installs: std::sync::OnceLock<Arc<crate::plugins::install::Installer>>,
    /// Developer mode: plugins loaded from folders on this computer; set once the daemon is up.
    pub(crate) developer_mode: std::sync::OnceLock<Arc<crate::plugins::dev::DevMode>>,
    /// Each account's last usage reading, the base for the next one's rates (`instance.usage`).
    pub(crate) meters: Arc<crate::meters::Meters>,
    /// The desktop apps open in the accounts (`desktop.open`).
    pub(crate) desktop: crate::streams::desktop::DesktopSessions,
    /// Google Chrome in the accounts' Linux, their browser (`crate::guest_browser`).
    pub(crate) guest_browser: Arc<crate::guest_browser::GuestBrowser>,
    /// How many files the whole Mac has open, read once a minute.
    pub(crate) open_files: crate::open_files::OpenFiles,
    /// How many projects' conversations each account sees, remembered for a few seconds.
    pub(crate) conversation_projects: Arc<crate::conversations::ProjectCounts>,
    /// Each account's conversation list: what was read for it, and which lists clients watch.
    pub(crate) conversation_index: Arc<crate::conversations::Indexes>,
    pub(crate) started_at: Timestamp,
    pub(crate) recovered_from_crash: bool,
    /// scrypt work factor for new backups.
    pub(crate) backup_work_factor: u8,
    /// Keeps account copies on one consistent proxy record and credential pair.
    pub(crate) proxy_updates: tokio::sync::RwLock<()>,
    /// The proxy engine processes behind proxies the gateway cannot dial itself.
    pub(crate) proxy_cores: Arc<crate::proxy_core::ProxyCores>,
    /// Where proxies exit, and the time zones of the accounts that follow it.
    pub(crate) regions: Arc<crate::region::Regions>,
    /// Held while an account's own folder is found or made, so two requests never pick one.
    pub(crate) workspaces: tokio::sync::Mutex<()>,
    /// Held while the wallpaper's file and version change, so they always match.
    pub(crate) wallpaper_updates: tokio::sync::Mutex<()>,
    /// Held while the accounts' shared folders are worked out from the settings and handed to
    /// them, so folders worked out from older settings never replace newer ones.
    pub(crate) sharing_updates: tokio::sync::Mutex<()>,
    /// The shared folders the daemon keeps finding unusable, and since when.
    pub(crate) folder_outages: crate::sharing::Outages,
    /// Pictures being sent for the wallpaper, chunk by chunk.
    pub(crate) wallpaper_uploads: Arc<crate::wallpaper::upload::Uploads>,
    /// The voice input recording under way (`docs/voice-input.md`).
    pub(crate) voice: crate::voice::Voice,
    instance_updates: std::sync::Mutex<
        std::collections::HashMap<cm_model::InstanceId, Arc<tokio::sync::Mutex<()>>>,
    >,
    crash_notice_pending: AtomicBool,
    update_notice_pending: AtomicBool,
    /// `None` when the program file cannot be found; it then never counts as outdated.
    program: Option<ProgramFile>,
    /// Cancelled to begin shutting down.
    pub(crate) shutdown: CancellationToken,
    /// Cancelled once accounts have stopped, to close the remaining connections.
    pub(crate) closing: CancellationToken,
}

pub(crate) struct DaemonParts {
    pub(crate) paths: Paths,
    pub(crate) store: StoreHandle,
    pub(crate) events: EventBus,
    pub(crate) instances: InstanceRegistry,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) rules: FolderRules,
    pub(crate) disk_locations: Arc<crate::disk_locations::DiskLocations>,
    pub(crate) runtime: RuntimeKind,
    pub(crate) preferences: watch::Sender<Preferences>,
    pub(crate) logs: LogFeed,
    pub(crate) shortcuts: Shortcuts,
    pub(crate) components: Arc<Components>,
    pub(crate) logins: Arc<Logins>,
    pub(crate) engine_places: Arc<crate::engines::Places>,
    pub(crate) unverified: Arc<crate::engines::Unverified>,
    pub(crate) engine_offers: Arc<crate::engines::Offers>,
    pub(crate) endpoints: Endpoints,
    pub(crate) auth: Arc<crate::auth::Auth>,
    pub(crate) updates: Arc<crate::update::Updates>,
    pub(crate) guard: Option<Arc<GitGuard>>,
    pub(crate) mcp: Arc<McpHost>,
    pub(crate) proxy_cores: Arc<crate::proxy_core::ProxyCores>,
    pub(crate) guest_browser: Arc<crate::guest_browser::GuestBrowser>,
    pub(crate) regions: Arc<crate::region::Regions>,
    pub(crate) codex: Arc<crate::codex::Accounts>,
    pub(crate) recovered_from_crash: bool,
    /// The previous daemon stopped running accounts for an update.
    pub(crate) stopped_for_update: bool,
    pub(crate) backup_work_factor: u8,
    pub(crate) shutdown: CancellationToken,
}

/// What [`start_remote`] made that others of the daemon use too.
struct RemoteStarted {
    remote: crate::remote::Remote,
    machine: Arc<crate::remote::api::machine::daemon::DaemonMachine>,
    desk_input: Arc<crate::remote::push::desk::DeskInput>,
    accounts: Arc<crate::remote::accounts::DaemonAccounts>,
    lists: Arc<crate::remote::list::daemon::DaemonLists>,
    titles: Arc<crate::remote::list::names::ChatTitles>,
}

/// Phone remote control on the daemon's chat service. The simulated runtime keeps the
/// computer's sleep untouched and simulates its keyboard and mouse. The accounts and folders it
/// offers phones are the daemon's own once it is bound.
fn start_remote(
    parts: &DaemonParts,
    chat: &Arc<crate::chat::ChatService>,
    crews: &Arc<crate::remote::crew::daemon::DaemonCrews>,
    terminals: &Arc<crate::remote::api::terminal::Room>,
) -> RemoteStarted {
    use crate::remote::api::machine::daemon::DaemonMachine;
    use crate::remote::api::{Chats, Notes, PhoneApi, ServiceChats, Shared};
    use crate::remote::push::desk::{AtDesk, DeskInput};
    use crate::remote::{Remote, Setup, awake, power, presence, server};
    let is_simulated = parts.runtime == RuntimeKind::Fake;
    let power: Box<dyn power::Power> = if is_simulated {
        Box::new(power::Simulated::default())
    } else {
        Box::new(power::Platform::default())
    };
    let desk_input = Arc::new(if is_simulated {
        DeskInput::Simulated(std::sync::Mutex::new(None))
    } else {
        DeskInput::System
    });
    let presence: Arc<dyn presence::Presence> = if is_simulated {
        Arc::new(presence::Simulated)
    } else {
        Arc::new(presence::System)
    };
    let name = parts.auth.device_name().unwrap_or_default();
    let machine = Arc::new(DaemonMachine::new(crate::remote::computer_name(&name)));
    let accounts = Arc::new(crate::remote::accounts::DaemonAccounts::new(
        crate::remote::computer_name(&name),
    ));
    let conditions = crate::remote::api::resumable::conditions(
        parts.events.subscribe(),
        parts.shutdown.child_token(),
    );
    let chats: Arc<dyn Chats> = Arc::new(ServiceChats::new(
        Arc::clone(chat),
        Arc::clone(&machine),
        conditions,
    ));
    let lists = Arc::new(crate::remote::list::daemon::DaemonLists::new(
        parts.mcp.home().to_owned(),
    ));
    let feeds = crate::remote::list::feed::ListFeeds::new(
        Arc::clone(&lists) as Arc<dyn crate::remote::list::Lists>
    );
    feeds.start(parts.shutdown.child_token());
    let titles = Arc::clone(feeds.titles());
    let shared = Arc::new(Shared {
        chats: Arc::clone(&chats),
        machine: Arc::clone(&machine) as Arc<dyn crate::remote::api::Machine>,
        notes: Arc::new(Notes::default()),
        accounts: Arc::clone(&accounts) as Arc<dyn crate::remote::accounts::Accounts>,
        crews: Arc::clone(crews) as Arc<dyn crate::remote::crew::Crews>,
        lists: feeds,
        answers: crate::remote::api::Answers::default(),
        terminals: Arc::clone(terminals),
    });
    let remote = Remote::start(Setup {
        server: Arc::new(server::AuthServer(Arc::clone(&parts.auth))),
        secrets: Arc::clone(&parts.secrets),
        store: parts.store.clone(),
        events: parts.events.clone(),
        preferences: parts.preferences.subscribe(),
        turns: Arc::new(awake::ChatTurns::follow(
            &chats,
            parts.shutdown.child_token(),
        )),
        power,
        services: Box::new(PhoneApi::new(Arc::clone(&shared))),
        shared,
        desk: Arc::new(AtDesk {
            chats: Arc::clone(chat),
            input: Arc::clone(&desk_input),
        }),
        presence,
        shutdown: parts.shutdown.child_token(),
    });
    RemoteStarted {
        remote,
        machine,
        desk_input,
        accounts,
        lists,
        titles,
    }
}

impl Daemon {
    pub(crate) fn new(parts: DaemonParts) -> Arc<Self> {
        let accounts = Arc::new(crate::team::Accounts::default());
        let team = crate::team::Team::new(
            parts.store.clone(),
            parts.events.clone(),
            parts.paths.instances_dir(),
            Arc::clone(&accounts) as Arc<dyn crate::team::Linux>,
            crate::team::Computer::new(
                parts.mcp.login_environment(),
                parts.mcp.children().clone(),
                parts.mcp.home().to_owned(),
                parts.shortcuts.program().map(Path::to_path_buf),
            ),
            {
                let preferences = parts.preferences.subscribe();
                Box::new(move || {
                    let preference = preferences.borrow().language;
                    preference.resolve(system_locale().as_deref())
                })
            },
        );
        let crew = crate::crew::Crew::new(crate::crew::Setup {
            store: parts.store.clone(),
            events: parts.events.clone(),
            team: Arc::clone(&team),
            linux: Arc::clone(&accounts) as Arc<dyn crate::team::Linux>,
            codex: Arc::clone(&parts.codex) as Arc<dyn crate::codex::CodexAccounts>,
            data: parts.paths.data_dir().to_owned(),
            language: {
                let preferences = parts.preferences.subscribe();
                Box::new(move || {
                    let preference = preferences.borrow().language;
                    preference.resolve(system_locale().as_deref())
                })
            },
        });
        crew.bind_host_jobs(Arc::clone(parts.mcp.host_jobs()));
        let ssh_servers = crate::ssh_servers::SshServers::new(
            parts.store.clone(),
            Arc::clone(&parts.secrets),
            parts.events.clone(),
            parts.paths.instances_dir(),
            parts.mcp.home().to_owned(),
        );
        ssh_servers.bind_proxy_cores(Arc::clone(&parts.proxy_cores));
        let chat_hosts = crate::chat_host::ChatHosts::new(
            parts.paths.data_dir(),
            &parts.paths.run_dir(),
            parts.events.clone(),
            parts.preferences.subscribe(),
            parts.instances.idle_unit(),
        );
        chat_hosts.follow(parts.shutdown.child_token());
        let chat_archive = Arc::new(crate::chat::DaemonArchive::default());
        let chat_engines = crate::engines::conversations::DaemonEngines::new(parts.store.clone());
        let chat = crate::chat::ChatService::new(crate::chat::Surroundings {
            hosts: Arc::clone(&chat_hosts),
            accounts: {
                let archive = Arc::clone(&chat_archive);
                Arc::new(move |id| archive.has_account(id))
            },
            engines: Arc::clone(&chat_engines) as Arc<dyn crate::chat::engines::Engines>,
            archive: Arc::clone(&chat_archive) as Arc<dyn crate::chat::Archive>,
        });
        // Until `crew::start` is done.
        chat.hidden.wait();
        crate::chat::follow(&chat, parts.events.clone(), parts.shutdown.child_token());
        let remote_crews = Arc::new(crate::remote::crew::daemon::DaemonCrews::new(
            parts.mcp.home().to_owned(),
            parts.events.clone(),
            crew.answered(),
        ));
        let phone_terminals = Arc::new(crate::remote::api::terminal::Room::default());
        let RemoteStarted {
            remote,
            machine,
            desk_input,
            accounts: remote_accounts,
            lists: remote_lists,
            titles: chat_titles,
        } = start_remote(&parts, &chat, &remote_crews, &phone_terminals);
        let notice_window = {
            let preferences = parts.preferences.borrow();
            let language = preferences.language.resolve(system_locale().as_deref());
            crate::desk_notices::NoticeWindow::new(parts.events.clone(), &preferences, language)
        };
        let closing = CancellationToken::new();
        {
            let (closing, cores) = (closing.clone(), Arc::clone(&parts.proxy_cores));
            tokio::spawn(async move {
                closing.cancelled().await;
                cores.stop_all();
            });
        }
        let authorizations = crate::engines::Authorizations::new(
            parts.events.clone(),
            Arc::clone(&parts.logins),
            parts.unverified,
        );
        let daemon = Arc::new(Self {
            feedback: crate::feedback::Drafts::new(parts.paths.cache_dir().join("feedback")),
            claude_reports: crate::feedback::ClaudeReports::new(
                parts.paths.data_dir().join("feedback").join("claude"),
                parts.events.clone(),
            ),
            share_pages: crate::share_pages::SharePages::new(
                parts.store.clone(),
                parts.events.clone(),
                Arc::new(crate::share_pages::AuthServer::new(Arc::clone(&parts.auth))),
            ),
            app_store: crate::app_store::AppStore::new(
                Arc::clone(&parts.auth),
                parts.events.clone(),
                &parts.paths,
            ),
            plugins: Arc::default(),
            plugin_installs: std::sync::OnceLock::new(),
            developer_mode: std::sync::OnceLock::new(),
            team,
            crew,
            crew_leads: std::sync::OnceLock::new(),
            session_consent: std::sync::OnceLock::new(),
            chat_hosts,
            remote,
            remote_accounts,
            phone_terminals,
            chat,
            chat_titles,
            notice_window,
            chat_archive,
            desk_input,
            ssh_servers,
            ssh: crate::ssh_access::LocalSsh::new(
                parts.paths.profile(),
                parts.shortcuts.home(),
                parts.shortcuts.program(),
                parts.shortcuts.ssh_client(),
            ),
            paths: parts.paths,
            store: parts.store,
            events: parts.events,
            instances: parts.instances,
            secrets: parts.secrets,
            rules: parts.rules,
            disk_locations: parts.disk_locations,
            disk_moves: crate::disk_move::DiskMoves::default(),
            runtime: parts.runtime,
            preferences: parts.preferences,
            logs: parts.logs,
            shortcuts: parts.shortcuts,
            components: parts.components,
            authorizations,
            engine_offers: parts.engine_offers,
            claude_models: crate::claude_models::ClaudeLists::default(),
            codex: parts.codex,
            logins: parts.logins,
            engine_places: parts.engine_places,
            endpoints: parts.endpoints,
            auth: parts.auth,
            updates: parts.updates,
            guard: parts.guard,
            mcp: parts.mcp,
            ports: crate::port_forward::PortForwards::new(),
            monitoring: crate::monitoring::Monitoring::new(),
            meters: Arc::default(),
            desktop: parts.guest_browser.desktop().clone(),
            guest_browser: parts.guest_browser,
            open_files: crate::open_files::OpenFiles::new(),
            conversation_projects: Arc::default(),
            conversation_index: Arc::default(),
            started_at: Timestamp::now(),
            recovered_from_crash: parts.recovered_from_crash,
            backup_work_factor: parts.backup_work_factor,
            proxy_updates: tokio::sync::RwLock::new(()),
            proxy_cores: parts.proxy_cores,
            regions: parts.regions,
            workspaces: tokio::sync::Mutex::new(()),
            wallpaper_updates: tokio::sync::Mutex::new(()),
            sharing_updates: tokio::sync::Mutex::new(()),
            folder_outages: crate::sharing::Outages::default(),
            wallpaper_uploads: Arc::default(),
            voice: crate::voice::Voice::default(),
            instance_updates: std::sync::Mutex::default(),
            crash_notice_pending: AtomicBool::new(parts.recovered_from_crash),
            update_notice_pending: AtomicBool::new(parts.stopped_for_update),
            program: ProgramFile::current(),
            shutdown: parts.shutdown,
            closing,
        });
        daemon.regions.bind(&daemon);
        daemon.codex.bind(&daemon);
        daemon.chat_archive.bind(Arc::downgrade(&daemon));
        let opener = Arc::new(crate::chat::handle::DaemonOpener {
            daemon: Arc::downgrade(&daemon),
        });
        let claude = crate::chat::runners::DaemonStarter::new(opener.clone());
        let accounts_of = Arc::downgrade(&daemon);
        let servers = crate::mcp::codex::Servers::new(
            Arc::clone(&daemon.mcp),
            daemon.codex.clone(),
            Box::new(move |id| {
                accounts_of
                    .upgrade()?
                    .instances
                    .get(id)?
                    .account()?
                    .mcp_bridge()
            }),
        );
        let codex =
            crate::chat::codex::CodexStarter::new(opener, daemon.codex.clone(), Arc::new(servers));
        daemon
            .chat
            .use_starter(Arc::new(crate::chat::by_provider::ByProvider::new(
                Arc::new(claude),
                Arc::new(codex),
            )));
        accounts.bind(Arc::downgrade(&daemon));
        daemon.mcp.bind_crew(Arc::clone(&daemon.crew));
        daemon.mcp.bind_chats(&daemon.chat);
        daemon.mcp.bind_ssh(Arc::clone(&daemon.ssh_servers));
        daemon
            .claude_reports
            .bind(Arc::new(crate::feedback::claude::DaemonPipeline::new(
                Arc::downgrade(&daemon),
            )));
        daemon.mcp.bind_feedback(Arc::clone(&daemon.claude_reports));
        daemon.mcp.bind_pages(Arc::clone(&daemon.share_pages));
        daemon.mcp.bind_plugins(Arc::clone(&daemon.plugins));
        #[cfg(all(feature = "fake", unix))]
        crate::testing::register(&daemon);
        daemon.ssh_servers.bind_daemon(Arc::downgrade(&daemon));
        chat_engines.bind(Arc::downgrade(&daemon));
        machine.bind(&daemon);
        remote_crews.bind(&daemon);
        remote_lists.bind(&daemon);
        let chat = Arc::downgrade(&daemon.chat);
        tokio::spawn(async move {
            if let Some(chat) = chat.upgrade() {
                chat.recall_desktop_modes().await;
            }
        });
        daemon
    }

    pub(crate) fn profile(&self) -> Profile {
        self.paths.profile()
    }

    pub(crate) fn instance_update_lock(
        &self,
        id: cm_model::InstanceId,
    ) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .instance_updates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(locks.entry(id).or_default())
    }

    /// What may be shared now: the fixed rules, also protecting the folder that holds the
    /// terminal commands, which moves when they are installed elsewhere, and the folders that
    /// hold accounts' disks.
    pub(crate) fn folder_rules(&self) -> FolderRules {
        let commands = self
            .preferences
            .borrow()
            .shortcuts
            .as_ref()
            .map(|shortcuts| std::path::PathBuf::from(&shortcuts.dir));
        let disks = self.disk_locations.roots();
        self.rules
            .clone()
            .with_protected(commands.into_iter().chain(disks))
    }

    pub(crate) fn language(&self) -> Language {
        let preference = self.preferences.borrow().language;
        preference.resolve(system_locale().as_deref())
    }

    /// True exactly once after a crash, for the first subscriber.
    pub(crate) fn take_crash_notice(&self) -> bool {
        self.crash_notice_pending.swap(false, Ordering::AcqRel)
    }

    /// True exactly once after the previous daemon stopped accounts for an update, for the
    /// first subscriber.
    pub(crate) fn take_update_notice(&self) -> bool {
        self.update_notice_pending.swap(false, Ordering::AcqRel)
    }

    /// Whether an update replaced this daemon's program since it started.
    pub(crate) fn is_outdated(&self) -> bool {
        self.program.as_ref().is_some_and(ProgramFile::is_replaced)
    }

    /// Whether stopping the daemon would interrupt running accounts, sessions or a disk's move.
    pub(crate) fn is_busy(&self) -> bool {
        self.instances.all().iter().any(|handle| {
            let status = handle.status();
            status.state.is_active()
                || status.sessions > 0
                || matches!(status.state, InstanceState::Moving { .. })
        })
    }
}
