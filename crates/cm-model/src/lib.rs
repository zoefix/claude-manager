//! Domain types and validation. No I/O, apart from time zone names being checked
//! against jiff's time zone database.

mod backup;
mod browser_local_service;
mod build_place;
mod chat_engine;
mod claude_engine;
mod claude_version;
mod cross_account;
mod desktop_app;
mod environment;
mod folder;
mod guest_path;
mod hardware;
pub mod heavy_command;
mod id;
mod instance;
mod instance_ref;
mod launch_options;
mod login_session;
mod name;
pub mod plain_text;
mod preferences;
mod profile;
mod provider;
mod proxy;
mod proxy_location;
pub mod redact;
mod shortcut;
mod validation;

pub use backup::BackupPassword;
pub use browser_local_service::BrowserLocalServiceTarget;
pub use build_place::BuildPlace;
pub use chat_engine::ChatEngine;
pub use claude_engine::ClaudeEngineSetting;
pub use claude_version::{ClaudeVersion, ClaudeVersionError, LATEST_CLAUDE_VERSION};
pub use cross_account::{CrossAccountConsent, MAX_CROSS_ACCOUNT_CONSENTS};
pub use desktop_app::DesktopApp;
pub use environment::{Environment, Locale, Timezone};
pub use folder::{Folder, FolderIdentity, LINUX_RESERVED_PATHS, MAX_FOLDERS, covered_linux_path};
#[cfg(windows)]
pub use guest_path::from_host as guest_path_from_host;
pub use guest_path::{guest_path, host_path, windows_host_path};
pub use hardware::{
    AcpiIdentity, ArmCpuModel, BiosIdentity, BoardIdentity, ChassisIdentity, CpuIdentity,
    CpuVendor, DiskIdentity, DiskModel, DisplayIdentity, GpuIdentity, GpuModel, HardwareArch,
    HardwareEdit, HardwareError, HardwarePresentation, HardwareProfile, HostIdentity, MemoryModule,
    NicIdentity, NicModel, PresetSummary, SystemIdentity, TpmIdentity, UsbControllerModel,
    UsbDevice, legacy_mac, preset_summaries,
};
pub use id::{
    DiskLocationId, FolderId, InstanceId, LoginRequestId, ProxyId, SessionId, SshServerId,
};
pub use instance::{Color, Instance, InvalidSlot, MAX_TASK_LIMIT, Resources, Slot, is_task_limit};
pub use instance_ref::{InstanceRef, is_command_name, parse_command};
pub use launch_options::{
    MAX_LAUNCH_OPTIONS, NEW_ACCOUNT_LAUNCH_OPTIONS, is_launch_option_id, tidy_launch_options,
};
pub use login_session::LoginSession;
pub use name::{InstanceName, ProxyName};
pub use preferences::{
    Appearance, Language, LanguagePreference, MAX_GLOSSARY_TERMS, NoticePreferences, Preferences,
    QuitBehavior, TerminalPreferences, VOICE_ANTHROPIC_BASE_URL, VOICE_ASR_ENDPOINT,
    VOICE_ASR_RESOURCE_ID, VOICE_ASR_RESOURCE_IDS, VOICE_MAC_MODIFIERS, VOICE_NAMED_KEYS,
    VOICE_OPENAI_BASE_URL, VOICE_SINGLE_MODIFIER_KEYS, VOICE_STYLE_LIGHT, VOICE_STYLE_PROMPT,
    VOICE_STYLE_RAW, VOICE_WINDOWS_MODIFIERS, VoiceAsr, VoiceHotkey, VoiceHotkeyKind, VoiceLlm,
    VoiceLlmProtocol, VoiceMode, VoiceOutputLanguage, VoicePart, VoicePreferences, VoiceProxy,
    VoiceStyle, VoiceTemperature, WallpaperFit, WallpaperPreferences,
};
pub use profile::Profile;
pub use provider::Provider;
pub use proxy::{Host, Proxy, ProxyCredentials, ProxyProtocol, authority};
pub use proxy_location::ProxyLocationOverride;
pub use shortcut::{ManagerName, ShortcutPreferences};
pub use validation::{
    BackupPasswordProblem, CredentialsProblem, HostProblem, NameProblem, ParseEnumError,
    ResourceField, ValidationError,
};
