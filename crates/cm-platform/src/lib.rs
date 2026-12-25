//! Paths, process helpers, secrets, and other OS integration.

mod account_policy;
#[cfg_attr(windows, path = "windows/app.rs")]
mod app;
mod app_launch;
mod appearance;
#[cfg(windows)]
#[path = "windows/atomic_file.rs"]
mod atomic_file;
#[cfg(any(windows, test))]
mod atomic_replace_policy;
#[cfg_attr(windows, allow(dead_code))]
mod bounded;
#[cfg_attr(windows, path = "windows/child.rs")]
mod child;
#[cfg(any(target_os = "macos", windows))]
pub mod clipboard_image;
mod cpu;
mod daemon_process;
mod disk_location;
#[cfg_attr(windows, path = "windows/disk_usage.rs")]
mod disk_usage;
#[cfg(any(windows, test))]
mod environment_block;
mod file_clone;
mod file_id;
#[cfg_attr(windows, path = "windows/folder.rs")]
mod folder;
pub mod folder_events;
#[cfg_attr(windows, path = "windows/folder_rules.rs")]
mod folder_rules;
#[cfg_attr(windows, path = "windows/home.rs")]
mod home;
mod hypervisor;
mod idle;
pub mod ipc;
mod keychain_wait;
#[cfg_attr(windows, path = "windows/limits.rs")]
mod limits;
#[cfg(target_os = "linux")]
mod linux;
mod locale;
mod lock;
mod login_session;
#[cfg_attr(target_os = "linux", path = "linux/machine.rs")]
#[cfg_attr(windows, path = "windows/machine.rs")]
mod machine;
mod mounted_disk;
#[cfg_attr(target_os = "linux", path = "linux/open_files.rs")]
#[cfg_attr(windows, path = "windows/open_files.rs")]
mod open_files;
mod os_version;
mod overrides;
#[cfg(any(windows, test))]
mod path_list;
mod paths;
pub mod power;
pub mod presence;
#[cfg(any(windows, test))]
mod private_access;
mod private_file;
#[cfg_attr(windows, path = "windows/process.rs")]
mod process;
#[cfg_attr(target_os = "linux", path = "linux/process_memory.rs")]
#[cfg_attr(windows, path = "windows/process_memory.rs")]
mod process_memory;
#[cfg(unix)]
mod process_tree;
#[cfg_attr(target_os = "linux", path = "linux/process_usage.rs")]
#[cfg_attr(windows, path = "windows/process_usage.rs")]
mod process_usage;
#[cfg_attr(target_os = "linux", path = "linux/secrets.rs")]
#[cfg_attr(windows, path = "windows/secrets.rs")]
mod secrets;
#[cfg_attr(windows, path = "windows/shell.rs")]
mod shell;
#[cfg_attr(windows, path = "windows/shortcut/mod.rs")]
mod shortcut;
#[cfg_attr(windows, path = "windows/signature.rs")]
mod signature;
#[cfg_attr(windows, path = "windows/spawn.rs")]
mod spawn;
mod ssh_config;
#[cfg(target_os = "macos")]
mod volumes;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, test))]
mod windows_child_thread_policy;

pub use account_policy::{
    AccountGuestKind, account_guest_name, set_disk_locations, windows_linux_account_sid,
    windows_linux_assets_sid,
};
#[cfg(windows)]
pub use app::installed_app_dir;
pub use app::{OpenAppError, open_app};
pub use app_launch::{AppLaunch, IN_BACKGROUND_FLAG};
pub use appearance::system_prefers_dark;
#[cfg(windows)]
pub use atomic_file::WindowsAtomicFile;
pub use bounded::CommandError;
#[cfg(windows)]
pub use child::{command_prompt, terminate_child_job};
pub use child::{
    spawn_child, spawn_child_allowing_breakaway, spawn_own_program, spawn_std_child,
    std_child_output,
};
pub use cpu::{CpuTimes, cpu_times};
pub use daemon_process::{
    DaemonProcess, Refusal, StopError, Stopped, is_app_process, recorded_daemon_pid,
};
pub use disk_location::{
    DISK_SPARE_BYTES, DiskFacts, DiskFolder, DiskFolderRefusal, DiskFolderRules,
    DiskLocationMarker, PreparedDiskLocation, check_disk_folder, disk_facts, own_disk_folders,
    prepare_disk_location, read_disk_location,
};
pub use disk_usage::{Count, DiskMeter, private_size};
pub use file_clone::clone_file_into;
pub use file_id::{file_identity, file_link_count};
pub use folder::{Denial, FolderError, FolderInfo, inspect_folder, os_error_code, repository_root};
pub use folder_rules::{FolderRuleViolation, FolderRules};
#[cfg(windows)]
pub use home::program_data_dir;
#[cfg(windows)]
pub use home::system_drive;
pub use home::user_home_dir;
pub use hypervisor::{EnableOutcome, HypervisorStatus, WhpxIrqchipFeatures, WhpxMemoryFeatures};
pub use idle::since_last_input;
pub use keychain_wait::{KEYCHAIN_PROMPT_AFTER, KeychainWait, keychain_wait};
pub use limits::raise_open_file_limit;
pub use locale::system_locale;
pub use lock::SingleInstanceLock;
pub use login_session::login_session;
#[cfg(not(windows))]
pub use machine::{HostHardware, host_hardware};
pub use machine::{
    VolumeInfo, filevault_status, hypervisor_status, is_hypervisor_supported, volume_info,
};
#[cfg(windows)]
pub use machine::{whpx_irqchip_features, whpx_memory_features};
pub use mounted_disk::mounted_disk;
pub use open_files::{OpenFileCount, OpenFileHolder, open_file_count, open_file_holders};
pub use os_version::os_version;
pub use overrides::{
    EnvOverride, enter_linked_window, env_override, is_installed_app, is_linked_window,
    is_remote_daemon, warn_about_ignored_overrides,
};
pub use paths::{
    Paths, PathsError, create_private_dir, create_private_dir_if_missing, create_private_dir_new,
    profile_from_env, without_verbatim_prefix,
};
pub use private_file::{
    check_owned_directory, check_owned_file, check_private_directory, check_private_file,
    is_reparse, open_without_links, protect_private_file,
};
pub use process::{ProcessIdentity, Termination, child_processes, terminate};
#[cfg(not(windows))]
pub use process_memory::process_footprint;
pub use process_memory::{available_memory_bytes, physical_memory_bytes};
#[cfg(unix)]
pub use process_tree::{ProcessMark, ProcessTree, group_exists};
pub use process_usage::{ProcessUsage, process_usage};
pub use secrets::{
    KeychainStore, MemoryStore, PAIRINGS_LIMIT, SecretError, SecretStore, VOICE_KEY_LIMIT,
};
#[cfg(not(windows))]
pub use shell::login_environment;
pub use shell::{ProbeError, ShellEntry, ShellKind, ShellReport, login_shell, probe};
pub use shortcut::{
    LinkChange, LinkDirError, LinkError, LinkStatus, LinkTarget, ShellFileError, add_path_block,
    added_path_block, check_link_dir, check_shell_file, command_names_in, command_path,
    install_link, is_command_file, link_status, path_block, prepare_link_dir, remove_link,
    remove_path_block, runs_program, startup_file,
};
#[cfg(windows)]
pub use windows::code_page::read_in_code_page;
#[cfg(windows)]
pub use windows::elevated::{ElevatedProcess, ElevatedStart, start_elevated};
#[cfg(windows)]
pub use windows::hypervisor_setup::{enable_hypervisor_platform, restart_windows};
#[cfg(windows)]
pub use windows::owner::own_new_files;

/// Embedded in `cm` so that Windows, where the terminal commands are copies of the program,
/// can tell earlier copies of Claude Manager's `cm` from anyone else's file.
pub const COMMAND_MARKER: &[u8] = b"dev.zoe.claude-manager:terminal-command:v1";
pub use signature::{CodeSignature, SignatureError, code_signature};
#[cfg(windows)]
pub use spawn::spawn_hidden_console;
#[cfg(unix)]
pub use spawn::{ChildExit, ReapedChild, reaped_child};
pub use spawn::{reap_in_background, spawn_detached};
pub use ssh_config::{SshConfigError, SshConfigFiles, SshHost, ssh_alias, ssh_name};
#[cfg(target_os = "macos")]
pub use volumes::{MountedVolume, mounted_volumes, volume_name, volume_space};
