import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { parseVoiceAccess, type VoiceAccess } from '@/features/voice/voiceState';
import { DaemonError, toApiError } from '@/ipc/errors';
import { detectHost, isWindows } from '@/lib/platform';

// The desktop shell's voice commands the settings use (`docs/voice-input.md`〈殼與介面之間〉).
// Each failure becomes a DaemonError, as the rest of the shell's commands do. In the browser
// preview there is no shell: permissions start undecided and asking grants them.

export type { VoiceAccess };
export type HotkeyState = VoiceAccess['hotkey'];

export type PermissionKind = 'microphone' | 'accessibility';

const ACCESS_EVENT = 'voice://access';

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

let preview: VoiceAccess | null = null;

function previewAccess(): VoiceAccess {
  preview ??= {
    microphone: 'notDetermined',
    accessibility: isWindows() ? 'notNeeded' : 'denied',
    hotkey: 'active',
  };
  return preview;
}

function isShell(): boolean {
  return detectHost() === 'tauri';
}

export function voicePermissions(): Promise<VoiceAccess> {
  if (!isShell()) return Promise.resolve({ ...previewAccess() });
  return command<unknown>('voice_permissions').then(parseVoiceAccess);
}

/**
 * Asks the system: the microphone's question while undecided (its settings page once refused,
 * and always on Windows), the Accessibility prompt on the Mac.
 */
export function requestVoicePermission(kind: PermissionKind): Promise<VoiceAccess> {
  if (!isShell()) {
    preview = { ...previewAccess(), [kind]: 'granted' };
    return Promise.resolve({ ...preview });
  }
  return command<unknown>('voice_request_permission', { kind }).then(parseVoiceAccess);
}

export function openPermissionSettings(kind: PermissionKind): Promise<void> {
  if (!isShell()) return Promise.resolve();
  return command<void>('open_system_settings', { pane: kind });
}

/**
 * Lets every key through the global hotkey while the settings record a new one: the shell
 * resumes on `false`, when the main window loses focus, or 30 seconds after the last `true`.
 * A shell without it changes nothing, so a failure is left unsaid.
 */
export function suspendVoiceHotkey(suspended: boolean): Promise<void> {
  if (!isShell()) return Promise.resolve();
  return command<void>('voice_suspend_hotkey', { suspended }).catch(() => {});
}

/** The shell's word whenever the hotkey is installed, removed, or waits for Accessibility. */
export function onVoiceAccess(listener: (access: VoiceAccess) => void): () => void {
  if (!isShell()) return () => {};
  let isActive = true;
  const stop = listen<unknown>(ACCESS_EVENT, ({ payload }) => {
    if (isActive) listener(parseVoiceAccess(payload));
  });
  return () => {
    isActive = false;
    stop.then((unlisten) => unlisten()).catch(() => {});
  };
}
