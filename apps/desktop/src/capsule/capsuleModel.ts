import type { VoiceState } from '@/features/voice/voiceState';

// What the capsule shows for a state the shell pushed.

export interface CapsuleModel {
  state: VoiceState | null;
}

export const EMPTY_CAPSULE: CapsuleModel = { state: null };

export function nextCapsule(_model: CapsuleModel, next: VoiceState): CapsuleModel {
  return { state: next };
}

/** The capsule's faces; a change of face cross-fades, a change within one only updates it. */
export type Face = 'listening' | 'working' | 'done' | 'cancelled' | 'failed' | 'card';

/** Words that would be lost get the card; a failure with nothing to keep stays a pill. */
export function isCard(state: VoiceState): boolean {
  return state.phase === 'failed' && Boolean(state.text?.trim());
}

export function faceOf(state: VoiceState): Face | null {
  switch (state.phase) {
    case 'idle':
      return null;
    case 'recording':
      return 'listening';
    case 'transcribing':
    case 'polishing':
    case 'inserting':
      return 'working';
    case 'failed':
      return isCard(state) ? 'card' : 'failed';
    default:
      return state.phase;
  }
}

/**
 * When a capsule that leaves on its own starts to fade and for how long, in milliseconds: all
 * of it is gone before the shell hides the window (1.2 s after done, 0.6 s after cancelled,
 * 2.5 s after a failure with nothing to keep). The card stays until it is answered.
 */
export function leavingOf(state: VoiceState): { delay: number; duration: number } | null {
  switch (faceOf(state)) {
    case 'done':
      return { delay: 650, duration: 380 };
    case 'cancelled':
      return { delay: 250, duration: 260 };
    case 'failed':
      return { delay: 2000, duration: 380 };
    default:
      return null;
  }
}
