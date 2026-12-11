import { detectHost } from '@/lib/platform';
import { createMockVoice } from './mockShell';
import { createShellVoice } from './shell';
import type { VoiceAccess, VoiceInsert, VoiceState } from './voiceState';

/** What the window asks of the desktop shell about voice input. */
export interface VoiceBridge {
  /**
   * Starts a session into the message box `tab` names (null: the one with the caret), or ends
   * the recording; the state after.
   */
  toggle(tab: string | null): Promise<VoiceState | null>;
  /** Drops the session: nothing is put in. */
  cancel(): Promise<void>;
  state(): Promise<VoiceState | null>;
  access(): Promise<VoiceAccess>;
  /** Asks for the microphone, or opens the system settings where it was refused. */
  requestMicrophone(): Promise<VoiceAccess>;
  onState(listener: (state: VoiceState) => void): () => void;
  onInsert(listener: (insert: VoiceInsert) => void): () => void;
  onAccess(listener: (access: VoiceAccess) => void): () => void;
}

let current: VoiceBridge | null = null;

/** The shell's in the app; a pretend one in the browser preview and in tests. */
export function voiceBridge(): VoiceBridge {
  current ??= detectHost() === 'tauri' ? createShellVoice() : createMockVoice();
  return current;
}

/** Tests: puts `bridge` in place of the one chosen by default (null picks again). */
export function provideVoiceBridge(bridge: VoiceBridge | null): void {
  current = bridge;
}
