import { parseVoiceState, type VoiceState } from '@/features/voice/voiceState';
import { detectHost } from '@/lib/platform';

// The capsule window has no Tauri permission at all (docs/voice-input.md, 〈膠囊視窗〉): the shell
// pushes each state into the page, and the page asks for its two actions by navigating to
// addresses the shell's navigation handler takes and cancels.

declare global {
  interface Window {
    /** The latest state the shell pushed, for a page that loads after it. */
    __cmVoiceState?: unknown;
    /** Whether the shell has the window on screen. */
    __cmCapsuleShown?: unknown;
  }
}

export const STATE_EVENT = 'cm-voice-state';
export const SHOWN_EVENT = 'cm-capsule-shown';
/** Where the preview and tests hear the actions, outside the shell. */
export const ACTION_EVENT = 'cm-voice-action';
const ACTION_ORIGIN = 'https://voice-capsule.invalid';

export type CapsuleAction = 'copy' | 'dismiss';

/** Calls `listener` with every state the shell pushes, starting with the one already there. */
export function onCapsuleState(listener: (state: VoiceState) => void): () => void {
  const deliver = (value: unknown) => {
    const state = parseVoiceState(value);
    if (state) listener(state);
  };
  const onEvent = (event: Event) => deliver((event as CustomEvent<unknown>).detail);
  window.addEventListener(STATE_EVENT, onEvent);
  if (window.__cmVoiceState !== undefined) deliver(window.__cmVoiceState);
  return () => window.removeEventListener(STATE_EVENT, onEvent);
}

/**
 * Calls `listener` whenever the shell shows or hides the window, starting with what it said last.
 * A hidden window draws nothing: the shell may push states to it that never show, and a browser
 * preview has no shell, so it counts as shown.
 */
export function onCapsuleShown(listener: (isShown: boolean) => void): () => void {
  const deliver = (value: unknown) => listener(value === true);
  const onEvent = (event: Event) => deliver((event as CustomEvent<unknown>).detail);
  window.addEventListener(SHOWN_EVENT, onEvent);
  deliver(detectHost() === 'tauri' ? window.__cmCapsuleShown : true);
  return () => window.removeEventListener(SHOWN_EVENT, onEvent);
}

/**
 * 「複製」 or 「關閉」. The shell copies the text it kept itself; nothing of the page's goes with it.
 * Outside the shell the page stays where it is and says so with an event instead.
 */
export function askShell(action: CapsuleAction): void {
  if (detectHost() !== 'tauri') {
    window.dispatchEvent(new CustomEvent(ACTION_EVENT, { detail: action }));
    return;
  }
  window.location.assign(`${ACTION_ORIGIN}/${action}`);
}
