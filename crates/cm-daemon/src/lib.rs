//! Background service that owns configuration, accounts, VMs, and networking.
//!
//! [`serve`] runs the daemon inside an existing tokio runtime (tests use it with a temporary
//! data folder); [`run`] is the `cm-daemon run` entry point with logging and signals.

mod account_archive;
mod account_files;
mod app_store;
pub mod auth;
mod avatar;
mod backup;
mod chat;
mod chat_host;
mod children;
mod claude_launch;
mod claude_models;
mod codex;
mod company_proxy;
mod components;
mod connection;
mod conversations;
mod crew;
mod cross_account;
mod daemon;
mod delivery;
mod desk_notices;
mod developer;
mod disk_locations;
mod disk_move;
mod dispatch;
mod doctor;
mod engines;
mod errors;
mod events;
#[cfg(all(feature = "fake", unix))]
mod fake_chats;
mod feedback;
mod folder_health;
mod folder_move;
mod free_name;
mod guard;
mod guest_browser;
mod handlers;
mod hardware_network;
mod hidden_proxy;
mod image_decode;
mod instance;
mod logging;
mod login;
mod mcp;
mod meters;
mod monitoring;
mod open_files;
mod options;
mod origin;
mod plugins;
mod port_forward;
mod program;
mod providers;
mod proxy_check;
mod proxy_core;
mod proxy_route;
mod proxy_upstream;
mod region;
mod releases;
mod remote;
mod resolve;
mod runtime;
mod seat_copies;
mod server;
mod share_pages;
mod sharing;
mod shortcuts;
#[cfg_attr(windows, path = "signals_windows.rs")]
mod signals;
mod ssh_access;
mod ssh_servers;
mod startup;
mod state_file;
mod store_handle;
mod streams;
mod team;
mod teams;
#[cfg(all(feature = "fake", unix))]
pub mod testing;
mod traffic;
mod update;
mod views;
mod voice;
mod wallpaper;

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use cm_model::Preferences;
use cm_platform::{FolderRules, Paths, PathsError, SingleInstanceLock, inspect_folder};
use cm_proto::{Event, RuntimeKind};
use cm_store::{Store, StoreError};
use thiserror::Error;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

pub use auth::{Intervals, Membership, MonitoringIntervals, ServerConfig, SigningKeys};
pub use logging::{LogFeed, LoggingError, LoggingGuard};
pub use options::{
    AppOpener, Endpoints, Options, RegionTiming, RuntimeChoice, ShortcutOptions, Timing,
};
pub use releases::{ReleaseConfig, ReleaseConfigError};
#[cfg(all(feature = "fake", unix))]
pub use runtime::SCRIPTED_CLAUDE;

use crate::auth::{Auth, AuthSetup};
use crate::children::ChildRegistry;
use crate::codex::CodexAccounts;
use crate::components::{ComponentPaths, Components};
use crate::daemon::{Daemon, DaemonParts};
use crate::disk_locations::DiskLocations;
use crate::errors::Chain;
use crate::events::EventBus;
use crate::instance::{ActorContext, InstanceRegistry, LastSeen};
use crate::login::Logins;
use crate::runtime::{Runtime, Services};
use crate::shortcuts::Shortcuts;
use crate::store_handle::StoreHandle;

/// How long connections get to finish once accounts have stopped.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

/// The stack of the runtime's threads in unoptimized builds, as `RUST_MIN_STACK` in
/// `.cargo/config.toml` gives tests.
#[cfg(debug_assertions)]
const DEBUG_THREAD_STACK: usize = 8 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error(transparent)]
    Paths(#[from] PathsError),
    #[error("could not take the daemon lock")]
    Lock(#[source] io::Error),
    #[error("could not prepare the data folder")]
    Prepare(#[source] io::Error),
    #[error("could not open the configuration database")]
    Store(#[from] StoreError),
    #[error("could not listen on {path}")]
    Listen {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not record a clean shutdown")]
    StateFile(#[source] io::Error),
    #[error("could not start the async runtime")]
    Runtime(#[source] io::Error),
    #[error("could not install signal handlers")]
    Signals(#[source] io::Error),
    #[error("a startup task failed")]
    Task(#[from] tokio::task::JoinError),
    #[error("could not open the component cache")]
    Components(#[from] cm_vm::image::ImageError),
}

/// Creates the data folders and takes the lock that keeps a single daemon per profile.
/// `None` means another daemon holds it.
pub fn acquire_lock(paths: &Paths) -> Result<Option<SingleInstanceLock>, DaemonError> {
    paths.create_all()?;
    paths.check_socket_path()?;
    SingleInstanceLock::try_acquire(&paths.lock_file()).map_err(DaemonError::Lock)
}

/// Runs the daemon until `shutdown` is cancelled or a client asks it to stop, then stops every
/// account (forcibly after the stop timeout) and records a clean shutdown.
pub async fn serve(
    options: Options,
    lock: SingleInstanceLock,
    logs: LogFeed,
    shutdown: CancellationToken,
) -> Result<(), DaemonError> {
    let Options {
        paths,
        runtime,
        secrets,
        home,
        timing,
        shortcuts: shortcut_options,
        endpoints,
        open_app,
    } = options;
    tracing::info!(
        profile = %paths.profile(),
        version = cm_proto::VERSION,
        login = ?cm_platform::login_session(),
        "starting"
    );

    let prepared_paths = paths.clone();
    let previous_run = tokio::task::spawn_blocking(move || startup::prepare(&prepared_paths))
        .await?
        .map_err(DaemonError::Prepare)?;

    let state_db = paths.state_db();
    let trash = paths.trash_dir();
    let account_directories = paths.instances_dir();
    let archive_data = paths.data_dir().to_owned();
    let archive_secrets = Arc::clone(&secrets);
    let opened = tokio::task::spawn_blocking(move || {
        let mut store = Store::open(&state_db)?;
        // Before anything checks a file of an account.
        let disk_locations = store.disk_locations()?;
        disk_locations::name_to_file_checks(&disk_locations);
        let accounts = store.list_instances()?;
        let accounts: Vec<_> = accounts.iter().map(|account| account.id).collect();
        let kept = account_files::undo_cut_short(&trash, &account_directories, &accounts);
        tokio::task::spawn_blocking(move || startup::purge_trash(&trash, &kept));
        account_archive::recover(&store, archive_secrets.as_ref(), &archive_data)
            .map_err(DaemonError::Prepare)?;
        hardware_network::reconcile(&mut store, &account_directories)?;
        conversations::upgrade(&mut store)?;
        plugins::grants::close_records(&mut store)?;
        Ok::<_, DaemonError>((store, disk_locations))
    })
    .await?;
    let (store, disk_locations) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            // Nothing ran: how the previous daemon ended still holds, so a refused start
            // (such as a database from a newer version) is not reported as a crash later.
            if let Err(write) = state_file::write(&paths.daemon_state(), previous_run) {
                tracing::warn!(error = %Chain(&write), "could not restore the previous run's state");
            }
            return Err(error);
        }
    };
    let initial_preferences = store.load_preferences()?;
    let instances = store.list_instances()?;
    let unverified = store.unverified_engines()?;
    let copy_checks = store.copy_checks()?;
    let copy_restrictions = store.copy_restrictions().unwrap_or_else(|error| {
        tracing::warn!(error = %Chain(&error), "the kept list of seats that may not be copied is damaged; nothing is restricted until the next list");
        None
    });
    let store = StoreHandle::new(store);
    let disk_locations = Arc::new(DiskLocations::new(&paths, store.clone(), disk_locations));

    let events = EventBus::new();
    let (preferences, preferences_receiver) =
        watch::channel::<Preferences>(initial_preferences.clone());
    let auth = Auth::open(
        endpoints.membership.clone(),
        AuthSetup {
            paths: &paths,
            secrets: Arc::clone(&secrets),
            store: store.clone(),
            events: events.clone(),
            preferences: preferences_receiver.clone(),
        },
    )
    .await;
    auth.copies().load(copy_checks, copy_restrictions);
    let updates = update::Updates::new(
        Arc::clone(&auth),
        endpoints.releases.clone(),
        preferences_receiver.clone(),
        paths.data_dir(),
        events.clone(),
    );
    let component_paths = ComponentPaths {
        linux: paths.components_dir().join("linux"),
        downloads: paths.downloads_dir(),
        trash: paths.trash_dir(),
    };
    let component_releases = endpoints.releases.clone();
    let component_events = events.clone();
    let components = tokio::task::spawn_blocking(move || {
        Components::open(component_paths, component_releases, component_events)
    })
    .await??;
    let components = Arc::new(components);
    let logins = Logins::new(events.clone(), paths.profile(), open_app);
    let children = ChildRegistry::new(paths.pids_dir());
    let protected_paths = protected_paths(&paths, &shortcut_options, &initial_preferences);
    let mcp = mcp::McpHost::new(
        home.clone(),
        store.clone(),
        Arc::clone(&secrets),
        children.clone(),
        paths.instances_dir(),
    );
    let proxy_cores = Arc::new(proxy_core::ProxyCores::new(
        children.clone(),
        paths.run_dir(),
    ));
    let engine_places = Arc::<engines::Places>::default();
    let unverified = engines::Unverified::new(store.clone(), unverified);
    let guest_browser = guest_browser::GuestBrowser::new(events.clone(), Arc::clone(&logins));
    mcp.bind_guest_browser(Arc::clone(&guest_browser));
    let services = Services {
        paths: paths.clone(),
        home: home.clone(),
        children,
        proxy_cores: Arc::clone(&proxy_cores),
        store: store.clone(),
        secrets: Arc::clone(&secrets),
        components: Arc::clone(&components),
        logins: Arc::clone(&logins),
        engine_places: Arc::clone(&engine_places),
        unverified: Arc::clone(&unverified),
        idle_unit: timing.idle_unit,
        protected_paths: protected_paths.clone(),
        disk_locations: Arc::clone(&disk_locations),
        mcp: Arc::clone(&mcp),
        guest_browser: Arc::clone(&guest_browser),
        preferences: preferences_receiver.clone(),
    };
    let runtime = Runtime::new(runtime, timing, services).map(Arc::new);
    let runtime_kind = runtime
        .as_ref()
        .map_or(RuntimeKind::None, |runtime| runtime.kind());
    if runtime_kind == RuntimeKind::Real {
        mcp.warm_up();
    }
    let regions = region::Regions::new(timing.region);
    let registry = InstanceRegistry::new(ActorContext {
        events: events.clone(),
        auth: Arc::clone(&auth),
        runtime,
        preferences: preferences_receiver,
        idle_unit: timing.idle_unit,
        stop_timeout: timing.stop_timeout,
        lifecycle: tokio::sync::RwLock::default(),
        desktop: guest_browser.desktop().clone(),
        regions: Arc::clone(&regions),
    });
    let mut sign_ins = engines::seen::load(&store).await;
    let codex = codex::Accounts::load(&store, &instances).await;
    for instance in instances {
        let seen = LastSeen {
            engines: sign_ins.remove(&instance.id),
            codex: codex.status(instance.id),
        };
        registry.spawn_seen(instance, seen);
    }
    let engine_offers = engines::Offers::load(&store, events.clone()).await;
    let guard = guard::start(&paths, &home, events.clone()).await;
    let rules = folder_rules(home, &protected_paths);
    let socket = paths.socket();
    let paths_profile = paths.profile();
    let daemon = Daemon::new(DaemonParts {
        paths,
        store,
        events,
        instances: registry,
        secrets,
        rules,
        disk_locations,
        runtime: runtime_kind,
        preferences,
        logs,
        shortcuts: Shortcuts::new(shortcut_options, paths_profile),
        components,
        logins,
        engine_places,
        unverified,
        engine_offers,
        endpoints,
        auth,
        updates,
        recovered_from_crash: !previous_run.clean_shutdown,
        stopped_for_update: previous_run.clean_shutdown && previous_run.stopped_for_update,
        backup_work_factor: timing.backup_work_factor,
        guard,
        mcp,
        proxy_cores,
        guest_browser,
        regions,
        codex,
        shutdown,
    });
    // Before anything can start an account.
    region::follow(&daemon);
    codex::follow(&daemon);
    disk_move::recover(&daemon).await;
    {
        let daemon = Arc::clone(&daemon);
        let _ = tokio::task::spawn_blocking(move || daemon.feedback.clear_leftovers()).await;
    }
    // Before anything offers a model, and before a conversation goes on.
    daemon.claude_models.load(&daemon.store).await;
    crew::take_over(&daemon).await;
    daemon.team.load_quota().await;
    desk_notices::follow(&daemon);
    remote::accounts::follow(&daemon);
    daemon.team.start_quota_probes();
    // Simulated accounts are for development and tests: there agents' usage is only read from
    // the agents' own programs, never from the user's files (Codex's records, sign-ins).
    if runtime_kind == RuntimeKind::Fake {
        daemon.team.read_agent_commands_only();
    }
    daemon.team.start_agent_quota();
    if cross_account::ANSWERS {
        let _ = daemon
            .session_consent
            .set(Arc::new(cross_account::Consents::new(&daemon)));
    }
    // Last: what an earlier daemon left of conversations is cleared before tasks go on in them.
    crew::start(&daemon).await;
    shortcuts::repair_at_startup(&daemon).await;
    ssh_access::repair_at_startup(&daemon).await;
    ssh_access::follow(&daemon);
    guest_browser::follow_logins(&daemon);
    sharing::sync(&daemon).await;
    sharing::follow(&daemon, timing.folder_recheck);
    disk_locations::follow(&daemon, timing.folder_recheck);
    account_files::follow(&daemon, timing.folder_recheck);
    port_forward::follow(&daemon);
    guard::follow(&daemon);
    auth::follow(&daemon);
    engines::seen::follow(&daemon);
    engines::offers::follow(&daemon);
    claude_models::follow(&daemon);
    monitoring::follow(&daemon);
    update::follow(&daemon);
    delivery::follow(&daemon);
    app_store::follow(&daemon);
    daemon.plugins.attach(&daemon);
    plugins::install::follow(&daemon);
    plugins::dev::follow(&daemon);
    traffic::follow(&daemon);
    conversations::follow(&daemon);
    open_files::follow(&daemon);
    #[cfg(all(feature = "fake", unix))]
    fake_chats::start(&daemon);

    let listener = server::bind(&socket).map_err(|source| DaemonError::Listen {
        path: socket.clone(),
        source,
    })?;
    let connections = TaskTracker::new();
    let accepting = tokio::spawn(server::accept(
        Arc::clone(&daemon),
        listener,
        connections.clone(),
    ));
    tracing::info!(socket = %socket.display(), runtime = ?runtime_kind, "ready");

    daemon.shutdown.cancelled().await;
    stop(&daemon, accepting, connections, timing).await;
    drop(lock);
    tracing::info!("stopped");
    Ok(())
}

async fn stop(
    daemon: &Arc<Daemon>,
    accepting: tokio::task::JoinHandle<()>,
    connections: TaskTracker,
    timing: Timing,
) {
    tracing::info!("stopping");
    let _ = accepting.await;
    remove_quietly(&daemon.paths.socket());
    daemon.auth.before_stop().await;
    // Stopping accounts because the app was updated is worth telling the next daemon's user.
    let stopped_for_update = daemon.is_outdated() && daemon.is_busy();
    daemon.events.publish(Event::DaemonStopping);
    daemon.plugins.stop_all().await;
    // Before the accounts stop: their programs ending with them must not move a goal.
    if let Some(leads) = daemon.crew_leads.get() {
        leads.stop_all().await;
    }
    daemon.crew.shutdown().await;
    daemon.ports.shutdown().await;
    daemon.team.shutdown();
    daemon.ssh_servers.shutdown();
    daemon.instances.shutdown_all(timing.stop_timeout).await;
    daemon.disk_moves.halt().await;
    daemon.monitoring.settle().await;
    guard::stop(daemon).await;
    daemon.closing.cancel();
    connections.close();
    if tokio::time::timeout(CLOSE_GRACE, connections.wait())
        .await
        .is_err()
    {
        tracing::warn!("some connections did not close in time");
    }
    let store = daemon.store.clone();
    if let Err(error) = store.call(|store| store.checkpoint()).await {
        tracing::warn!(code = %error.code, "could not checkpoint the database");
    }
    remove_quietly(&daemon.paths.pid_file());
    let state = state_file::DaemonState {
        clean_shutdown: true,
        stopped_for_update,
    };
    if let Err(error) = state_file::write(&daemon.paths.daemon_state(), state) {
        tracing::error!(error = %Chain(&error), "could not record a clean shutdown");
    }
}

fn remove_quietly(path: &std::path::Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "could not remove a file")
        }
    }
}

/// Claude Manager's own folders, which Linux must never see, not even inside a shared folder:
/// the app's data and logs, and the folders holding the terminal commands (the installed one
/// and this profile's default), whose programs run on this computer.
fn protected_paths(
    paths: &Paths,
    shortcuts: &ShortcutOptions,
    preferences: &Preferences,
) -> Vec<PathBuf> {
    let default_commands = match paths.profile() {
        cm_model::Profile::Prod => shortcuts.home.join(".local/bin"),
        cm_model::Profile::Dev => shortcuts
            .home
            .join(".local/share")
            .join(paths.profile().app_id())
            .join("bin"),
    };
    let installed = preferences
        .shortcuts
        .as_ref()
        .map(|shortcuts| PathBuf::from(&shortcuts.dir));
    [
        paths.data_dir().to_owned(),
        paths.log_dir().to_owned(),
        default_commands,
    ]
    .into_iter()
    .chain(installed)
    .collect()
}

/// The `protected` folders are never shared. They are compared both as given and in their
/// canonical spelling, when it can be read.
fn folder_rules(home: PathBuf, protected: &[PathBuf]) -> FolderRules {
    let home = inspect_folder(&home).map_or(home, |info| PathBuf::from(info.path));
    let canonical = protected
        .iter()
        .filter_map(|path| std::fs::canonicalize(path).ok());
    FolderRules::new(home, protected.iter().cloned().chain(canonical))
}

/// `cm-daemon presence-check`: the system's verification dialog once, changing nothing.
pub fn presence_check(args: &[String]) -> ExitCode {
    remote::presence::check::run(args)
}

/// `cm-daemon run [--foreground]`.
pub fn run(foreground: bool) -> ExitCode {
    // Started elevated, the daemon's folders would belong to the Administrators group.
    #[cfg(windows)]
    if let Err(error) = cm_platform::own_new_files() {
        eprintln!("cm-daemon: could not own new files: {error}");
    }
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(error) => return fail(&error),
    };
    let lock = match acquire_lock(&paths) {
        Ok(Some(lock)) => lock,
        // Another daemon is already running; nothing to do.
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => return fail(&error),
    };
    let feed = LogFeed::new();
    let _logging = match logging::init(paths.log_dir(), foreground, &feed) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("cm-daemon: {}", Chain(&error));
            None
        }
    };
    let options = match Options::from_env() {
        Ok(options) => options,
        Err(error) => return fail(&error),
    };
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all();
    // Unoptimized, `dispatch::run` keeps a stack slot for each of its branches: a request alone
    // takes about 1.6 MiB of the 2 MiB a thread has by default.
    #[cfg(debug_assertions)]
    builder.thread_stack_size(DEBUG_THREAD_STACK);
    let runtime = match builder.build() {
        Ok(runtime) => runtime,
        Err(error) => return fail(&DaemonError::Runtime(error)),
    };
    let result = runtime.block_on(async {
        let shutdown = CancellationToken::new();
        let children = ChildRegistry::new(options.paths.pids_dir());
        signals::install(shutdown.clone(), children).map_err(DaemonError::Signals)?;
        serve(options, lock, feed, shutdown).await
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => fail(&error),
    }
}

fn fail(error: &(dyn std::error::Error + 'static)) -> ExitCode {
    tracing::error!(error = %Chain(error), "the daemon failed");
    eprintln!("cm-daemon: {}", Chain(error));
    ExitCode::FAILURE
}
