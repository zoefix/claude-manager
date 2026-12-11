import type { VoiceState } from '@/features/voice/voiceState';

// What the capsule shows: the latest state, and the recent levels its waveform draws.

/** Bars in the waveform, newest at the right. */
export const WAVE_BARS = 34;

export interface CapsuleModel {
  state: VoiceState | null;
  levels: readonly number[];
}

export const EMPTY_CAPSULE: CapsuleModel = { state: null, levels: [] };

/** The capsule after `next` came: a new recording starts its waveform over. */
export function nextCapsule(model: CapsuleModel, next: VoiceState): CapsuleModel {
  if (next.phase !== 'recording') return { state: next, levels: model.levels };
  const isSame = model.state?.phase === 'recording' && model.state.session === next.session;
  const kept = isSame ? model.levels.slice(-(WAVE_BARS - 1)) : [];
  return { state: next, levels: [...kept, next.level] };
}
