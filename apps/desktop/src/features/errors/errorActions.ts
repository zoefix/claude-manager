import type { ErrorCode } from '@/ipc/types';

/** Buttons that fix a problem. Labels live under `errorAction.<id>`. */
export const ERROR_ACTION_IDS = [
  'retry',
  'startAgain',
  'restartAccount',
  'showLogs',
  'checkProxy',
  'editProxy',
  'chooseProxy',
  /** The account's settings, at its Claude Code version. */
  'chooseClaudeVersion',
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
  proxy_link_invalid: [],
  proxy_core_failed: ['showLogs'],
  // Windows only, picked by `params.reason`; macOS offers no fix.
  virtualization_unavailable: ['enableHypervisor', 'restartWindows', 'showRuntimeLogs'],
  vm_start_failed: ['startAgain', 'showLogs'],
  vm_crashed: ['startAgain', 'showLogs'],
  guest_unreachable: ['restartAccount', 'showLogs'],
  not_enough_disk: ['openStorageSettings'],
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
};

export function actionsFor(code: ErrorCode): readonly ErrorActionId[] {
  return ERROR_ACTIONS[code];
}
