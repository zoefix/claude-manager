import { isProxyNotStored } from '@/i18n/errorText';
import type { ApiError, ErrorCode } from '@/ipc/types';

/** Buttons that fix a problem. Labels live under `errorAction.<id>`. */
export const ERROR_ACTION_IDS = [
  'retry',
  'startAgain',
  /** Starts the account again too, where trying is all there is to it. */
  'tryAgain',
  'restartAccount',
  'showLogs',
  'checkProxy',
  'editProxy',
  'chooseProxy',
  /** The account's settings, at its Claude Code version. */
  'chooseClaudeVersion',
  /** The account's settings, at its time zone. */
  'chooseTimezone',
  'openComponents',
  'shareFolder',
  'reshareFolder',
  'openFolders',
  'openPrivacySettings',
  'openStorageSettings',
  'openCommandsSettings',
  'addToPath',
  'stopAllAndRetry',
  'revealSaved',
  /** Windows, by the reason virtualization is unavailable. */
  'enableHypervisor',
  'restartWindows',
  'showRuntimeLogs',
  /** macOS: asks, then moves the app into the Applications folder and opens it from there. */
  'moveToApplications',
  'revealApp',
  /** 「設定 › 開發者」, where developer mode is turned on. */
  'openDeveloperSettings',
  /** The account's settings, at how its Codex is installed. */
  'showCodexSetup',
  /** The same place, for who is signed in there. */
  'openCodexSettings',
  'signInToCodex',
  /** A shell in the account, for a file only the person changes. */
  'openShell',
] as const;

export type ErrorActionId = (typeof ERROR_ACTION_IDS)[number];

/**
 * What a person can do about each error, best fix first. Empty lists are errors fixed in
 * place: a form field, or a choice the sheet that asked already offers (the folder
 * overlap errors are answered by the share sheet itself).
 */
export const ERROR_ACTIONS: Record<ErrorCode, readonly ErrorActionId[]> = {
  invalid_request: [],
  not_found: [],
  busy: ['stopAllAndRetry', 'retry'],
  internal: ['retry', 'showLogs'],
  cancelled: ['retry'],
  disconnected: ['retry'],
  incompatible_version: ['stopAllAndRetry'],
  invalid_name: [],
  name_taken: [],
  invalid_host: [],
  invalid_port: [],
  invalid_resources: [],
  invalid_timezone: [],
  invalid_locale: [],
  invalid_claude_version: [],
  claude_version_too_old: [],
  confirmation_mismatch: [],
  proxy_unreachable: ['startAgain', 'checkProxy'],
  proxy_auth_failed: ['editProxy'],
  proxy_rejected: ['chooseProxy', 'checkProxy'],
  proxy_timeout: ['startAgain', 'checkProxy'],
  // Opens the first account still using it, to switch it to another proxy.
  proxy_in_use: ['chooseProxy'],
  proxy_not_set: ['chooseProxy'],
  proxy_managed: [],
  // A saved one; a link just pasted is fixed in the editor it was pasted into.
  proxy_link_invalid: ['editProxy'],
  proxy_core_failed: ['showLogs'],
  // Opens the part of the way that doesn't work: the proxy gone through, or the exit itself.
  proxy_front_unreachable: ['editProxy'],
  proxy_exit_unreachable: ['editProxy'],
  proxy_exit_no_internet: ['editProxy'],
  // Fixed in the editor it was chosen in, by choosing another one there.
  proxy_front_invalid: [],
  // A time zone the person chose needs no exit to tell it.
  proxy_location_unknown: ['tryAgain', 'chooseTimezone'],
  // Windows only, picked by `params.reason`; macOS offers no fix.
  virtualization_unavailable: ['enableHypervisor', 'restartWindows', 'showRuntimeLogs'],
  vm_start_failed: ['startAgain', 'showLogs'],
  vm_crashed: ['startAgain', 'showLogs'],
  guest_unreachable: ['restartAccount', 'showLogs'],
  // Linux was too busy to take it, mostly: the next start gives it again.
  timezone_not_set: ['startAgain', 'showLogs'],
  not_enough_disk: ['openStorageSettings'],
  // The account's own notice looks again, or finds the place anew.
  disk_missing: [],
  // Fixed where it was chosen, by choosing another folder.
  disk_location_unusable: [],
  // The sheet or the toast that tells of it offers to move again.
  disk_move_failed: [],
  disk_move_in_progress: [],
  instance_not_running: ['startAgain'],
  claude_not_installed: ['restartAccount'],
  // The account's settings pick another version; it applies at the next start.
  claude_version_unavailable: ['chooseClaudeVersion'],
  // The version installed before still runs; a restart tries again, or pick another one.
  claude_version_switch_failed: ['restartAccount', 'chooseClaudeVersion'],
  component_missing: ['openComponents'],
  download_failed: ['retry', 'openComponents'],
  checksum_mismatch: ['openComponents'],
  folder_not_shared: ['shareFolder'],
  folder_missing: ['openFolders'],
  folder_changed: ['reshareFolder'],
  folder_forbidden: [],
  folder_replaces_linux: [],
  folder_access_denied: ['openPrivacySettings'],
  not_a_directory: [],
  too_many_folders: ['openFolders'],
  folder_inside_shared: [],
  folder_contains_shared: [],
  workspace_overlaps_shared: ['openFolders'],
  shortcut_conflict: ['openCommandsSettings'],
  shortcut_dir_not_on_path: ['addToPath'],
  shortcut_dir_not_writable: ['openCommandsSettings'],
  shell_config_not_writable: ['openCommandsSettings'],
  // Saving the proxy's password again puts it back in the keychain.
  keychain_denied: ['retry', 'editProxy'],
  keychain_failed: ['retry', 'editProxy'],
  login_expired: [],
  // A conversation's panel offers the authorization or the sign-in itself.
  engine_not_authorized: [],
  engine_signed_out: [],
  engine_sign_in_ended: [],
  login_callback_failed: [],
  gui_unavailable: [],
  backup_wrong_password: [],
  backup_corrupt: [],
  backup_unsupported_version: [],
  backup_password_too_short: [],
  // The backup sheet asks whether to replace the file.
  backup_file_exists: [],
  account_archive_conflict: [],
  account_archive_unsupported: [],
  account_archive_source_changed: [],
  // Only the company can change it; the text says to ask them.
  account_copy_restricted: [],
  // The sheet that exports asks whether to go on without them.
  codex_worktrees_left_out: [],
  codex_sign_in_in_keyring: ['openCodexSettings'],
  file_in_use: [],
  file_name_invalid: [],
  file_too_large: [],
  browser_core_damaged: [],
  // Signing in has a screen of its own, in front of everything else.
  auth_required: [],
  server_unreachable: ['retry'],
  email_taken: [],
  email_not_registered: [],
  email_code_invalid: [],
  email_code_expired: [],
  rate_limited: [],
  turnstile_failed: [],
  user_banned: [],
  avatar_invalid: [],
  // The update screen covers the whole window; the other two are retried where they happened.
  update_required: [],
  update_invalid: ['retry'],
  update_failed: ['retry'],
  // Moving is offered only when the shell says it can work (`params.applications`).
  update_location_read_only: ['moveToApplications', 'revealApp'],
  // Moving it by hand in Finder is what is left.
  app_move_failed: ['revealApp'],
  // The proxy itself works; only looking up its address failed.
  exit_ip_unavailable: ['retry'],
  folder_unresponsive: ['retry', 'openFolders'],
  // The file changed after the guard reverted it; its saved copy is kept for comparing.
  guard_file_changed: ['revealSaved'],
  guard_not_restorable: [],
  // The personalization page offers reloading or keeping the draft itself.
  instructions_changed: [],
  // Only a Linux terminal can fix these; the page keeps what it showed.
  instructions_unsupported: [],
  instructions_too_large: [],
  // The SSH settings page says what to do about each of these in place.
  ssh_access_disabled: [],
  ssh_config_not_writable: ['retry'],
  ssh_alias_conflict: [],
  ssh_client_missing: [],
  // The SSH server's sheet and terminal answer the host key in place: compare, then trust.
  ssh_host_key_unknown: [],
  ssh_host_key_changed: [],
  // Fixed in the server's settings: the user name, the password or the key.
  ssh_auth_failed: [],
  ssh_connect_failed: ['retry'],
  ssh_key_invalid: [],
  ssh_key_passphrase_required: [],
  ssh_key_install_failed: ['retry'],
  // The delete dialog lists the servers that still connect through it.
  ssh_server_in_use: [],
  conversation_in_use: [],
  ssh_server_name_invalid: [],
  feedback_too_large: [],
  // The app reads the newer version and saves again itself.
  conflict: [],
  // Removing a phone in 「設定 › 手機」 is the way; the add sheet says so.
  phone_limit_reached: [],
  // The button that asked is pressed again; the sheet or the dialog that asked says so.
  presence_cancelled: [],
  presence_failed: [],
  presence_timed_out: [],
  // The server paused phone remote for everyone; whoever asked offers to try again later.
  phone_remote_off: [],
  // Claude Desktop downloads through the account's proxy.
  desktop_install_failed: ['retry', 'checkProxy', 'showLogs'],
  // Only Anthropic can change which processors it builds for.
  desktop_unsupported: [],
  desktop_keyring_failed: ['retry', 'showLogs'],
  unavailable: [],
  store_closed: [],
  // Only the store's staff can lift a mute or a suspension, and both end by themselves.
  muted: [],
  store_suspended: [],
  plugin_unavailable: [],
  plugin_maintenance: [],
  plugin_not_installed: [],
  plugin_package_invalid: ['retry'],
  plugin_blocked: [],
  plugin_needs_newer_app: [],
  plugin_unsupported: [],
  plugin_start_failed: [],
  // Only the store can make someone a developer; the catalog says how to become one.
  not_developer: [],
  developer_mode_off: ['openDeveloperSettings'],
  // The system's own settings add a login password or Windows Hello; the text says where.
  presence_unavailable: [],
  // A plugin's conversation; the person trusts the folder in an ordinary conversation.
  folder_not_trusted: [],
  // Only 「設定 › 開發者」 applies, and it reads the application again to show where it stands.
  application_pending: [],
  already_developer: [],
  // Only the store's staff can lift it; reading and revoking keys still work.
  developer_suspended: [],
  // The key list beside the sheet revokes one.
  too_many_keys: [],
  // Voice input says what to fix in its own capsule and settings section.
  voice_not_configured: [],
  voice_auth_failed: [],
  voice_quota_exceeded: [],
  voice_unreachable: [],
  voice_timeout: ['retry'],
  voice_no_speech: [],
  voice_service_failed: ['retry', 'showLogs'],
  voice_too_long: [],
  // The settings offer typing the model's name instead.
  voice_models_unsupported: [],
  // Enabled in the Volcengine console, or another resource ID chosen in the settings.
  voice_resource_not_granted: [],
  // Closing tabs makes room; the tab that could not start offers to close itself.
  chat_limit_reached: [],
  // It mostly connects by itself a moment later.
  conversations_not_mounted: ['retry'],
  // The account's settings give it the one it lacks.
  provider_missing: [],
  // It mostly gets installed a moment later. Restarting would end the account's other work.
  codex_not_installed: ['showCodexSetup', 'retry'],
  codex_server_failed: ['retry', 'showLogs'],
  codex_signed_out: ['signInToCodex', 'retry'],
  // Tried again once the person has mended their own file.
  codex_settings_broken: ['openShell', 'retry'],
  // The card of the sign-in offers both ways again.
  codex_sign_in_timed_out: [],
  codex_device_code_off: [],
  codex_not_removed: ['retry'],
  claude_not_removed: ['retry'],
  // The conversation itself offers to bring it back.
  codex_conversation_archived: [],
  codex_conversation_missing: [],
  worktree_failed: ['retry'],
};

export function actionsFor(code: ErrorCode): readonly ErrorActionId[] {
  return ERROR_ACTIONS[code];
}

/** `actionsFor`, for an error whose parameters may put another fix first. */
export function actionsForError(error: ApiError): readonly ErrorActionId[] {
  // Until the proxy is entered again, trying again only says the same.
  return isProxyNotStored(error) ? ['editProxy', 'retry'] : actionsFor(error.code);
}
