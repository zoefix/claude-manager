import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { DaemonError, toApiError } from '@/ipc/errors';
import type { VoiceBridge } from './voiceBridge';
import { parseVoiceAccess, parseVoiceInsert, parseVoiceState } from './voiceState';

// Voice input's commands and events in the desktop shell (docs/voice-input.md, 〈殼與介面之間〉).
// Every call the interface makes to the shell for voice input is here.

const STATE_EVENT = 'voice://state';
const INSERT_EVENT = 'voice://insert';
const ACCESS_EVENT = 'voice://access';

async function command(name: string, args?: Record<string, unknown>): Promise<unknown> {
  try {
    return await invoke<unknown>(name, args);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

/** Subscribes to a shell event, payloads checked; unsubscribing works before listening started. */
function on<T>(
  event: string,
  parse: (payload: unknown) => T | null,
  listener: (value: T) => void,
): () => void {
  let isActive = true;
  const stop = listen<unknown>(event, ({ payload }) => {
    const value = parse(payload);
    if (isActive && value !== null) listener(value);
  });
  return () => {
    isActive = false;
    void stop.then((unlisten) => unlisten()).catch(() => {});
  };
}

export function createShellVoice(): VoiceBridge {
  return {
    toggle: async (tab) =>
      parseVoiceState(await command('voice_toggle', tab === null ? {} : { tab })),
    cancel: async () => {
      await command('voice_cancel');
    },
    state: async () => parseVoiceState(await command('voice_state')),
    access: async () => parseVoiceAccess(await command('voice_permissions')),
    requestMicrophone: async () =>
      parseVoiceAccess(await command('voice_request_permission', { kind: 'microphone' })),
    onState: (listener) => on(STATE_EVENT, parseVoiceState, listener),
    onInsert: (listener) => on(INSERT_EVENT, parseVoiceInsert, listener),
    onAccess: (listener) => on(ACCESS_EVENT, parseVoiceAccess, listener),
  };
}
