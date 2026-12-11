import { act } from '@testing-library/react';
import { vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { provideVoiceBridge, type VoiceBridge } from './voiceBridge';
import { forgetVoiceComposers } from './voiceComposers';
import { resetVoiceSession } from './voiceSession';
import { IDLE_STATE, type VoiceAccess, type VoiceInsert, type VoiceState } from './voiceState';

// Tests: a stand-in for the shell's voice input whose events the test sends itself.

export interface FakeVoice {
  bridge: VoiceBridge & {
    toggle: ReturnType<typeof vi.fn>;
    cancel: ReturnType<typeof vi.fn>;
    requestMicrophone: ReturnType<typeof vi.fn>;
    access: ReturnType<typeof vi.fn>;
  };
  /** Sends `voice://state`, filled in from the idle state. */
  state(patch: Partial<VoiceState>): void;
  insert(insert: VoiceInsert): void;
  access: VoiceAccess;
}

export function fakeVoice(access: Partial<VoiceAccess> = {}): FakeVoice {
  const states = new Set<(state: VoiceState) => void>();
  const inserts = new Set<(insert: VoiceInsert) => void>();
  const fullAccess: VoiceAccess = {
    microphone: 'granted',
    accessibility: 'granted',
    hotkey: 'active',
    ...access,
  };
  const bridge = {
    toggle: vi.fn(async (_tab: string | null) => null),
    cancel: vi.fn(async () => {}),
    state: async () => null,
    access: vi.fn(async () => fullAccess),
    requestMicrophone: vi.fn(async () => fullAccess),
    onState(listener: (state: VoiceState) => void) {
      states.add(listener);
      return () => states.delete(listener);
    },
    onInsert(listener: (insert: VoiceInsert) => void) {
      inserts.add(listener);
      return () => inserts.delete(listener);
    },
    onAccess: () => () => {},
  };
  provideVoiceBridge(bridge);
  return {
    bridge,
    access: fullAccess,
    state(patch) {
      const next = { ...IDLE_STATE, ...patch };
      act(() => {
        for (const listener of states) listener(next);
      });
    },
    insert(insert) {
      act(() => {
        for (const listener of inserts) listener(insert);
      });
    },
  };
}

/** Forgets the session, the boxes and the stand-in. */
export function resetVoice(): void {
  resetVoiceSession();
  forgetVoiceComposers();
  provideVoiceBridge(null);
}

/** Turns voice input on in the mock's settings, as the settings page would. */
export async function enableVoice(connection: MockConnection): Promise<void> {
  const preferences = await connection.client.call('prefs.get', null);
  await connection.client.call('prefs.update', { voice: { ...preferences.voice, enabled: true } });
}
