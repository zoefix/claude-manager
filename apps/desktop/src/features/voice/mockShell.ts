import type { VoiceBridge } from './voiceBridge';
import {
  IDLE_STATE,
  isActivePhase,
  type VoiceAccess,
  type VoiceInsert,
  type VoiceState,
} from './voiceState';

// The desktop shell's voice input, pretended for the browser preview: the microphone button
// records for a few seconds with a moving level, hears words, polishes them, and puts the result
// into the box that started it, through the same events the shell sends.
//
// Development only: `?mockVoice=denied` refuses the microphone, `?mockVoice=fail` ends every
// session with a service failure.

const LEVEL_EVERY_MS = 50;
const RECORD_MS = 2_800;
const TRANSCRIBE_MS = 650;
const POLISH_STEP_MS = 45;
const POLISH_CHARS_PER_STEP = 3;
const DONE_MS = 1_200;
const CANCELLED_MS = 600;

const HEARD = '嗯 幫我把 useVoice 這個 hook 改成非同步的 然後加一個單元測試 不要改動現有的介面';
const POLISHED =
  '把 `useVoice` hook 改成非同步。\n\n- 改用 async／await 寫法\n- 加上單元測試\n\n限制：不要改動現有的介面。';

type Scenario = 'denied' | 'fail' | null;

function scenarioFromUrl(): Scenario {
  if (!import.meta.env.DEV || typeof window === 'undefined') return null;
  const value = new URLSearchParams(window.location.search).get('mockVoice');
  return value === 'denied' || value === 'fail' ? value : null;
}

/** Something like speech: syllables that swell and fade, with breaths between words. */
function speechLevel(milliseconds: number): number {
  const seconds = milliseconds / 1000;
  const syllables =
    Math.abs(Math.sin(seconds * 9.1)) * 0.55 + Math.abs(Math.sin(seconds * 3.7)) * 0.3;
  const words = Math.sin(seconds * 1.9) > -0.55 ? 1 : 0.18;
  return Math.min(1, Math.max(0, (syllables + Math.random() * 0.15) * words));
}

export function createMockVoice(scenario: Scenario = scenarioFromUrl()): VoiceBridge {
  let state: VoiceState = IDLE_STATE;
  const stateListeners = new Set<(state: VoiceState) => void>();
  const insertListeners = new Set<(insert: VoiceInsert) => void>();
  let timers: number[] = [];
  let ticker: number | null = null;
  const access: VoiceAccess = {
    microphone: scenario === 'denied' ? 'denied' : 'granted',
    accessibility: 'granted',
    hotkey: 'active',
  };

  const set = (patch: Partial<VoiceState>) => {
    state = { ...state, ...patch };
    for (const listener of stateListeners) listener(state);
  };
  const later = (milliseconds: number, run: () => void) => {
    timers.push(window.setTimeout(run, milliseconds));
  };
  const stopAll = () => {
    for (const timer of timers) window.clearTimeout(timer);
    timers = [];
    if (ticker !== null) window.clearInterval(ticker);
    ticker = null;
  };

  const settle = (phase: 'done' | 'cancelled', after: number) => {
    later(after, () => {
      if (state.phase === phase) set({ ...IDLE_STATE });
    });
  };

  const polish = () => {
    set({ phase: 'polishing', level: 0, text: '' });
    let shown = 0;
    ticker = window.setInterval(() => {
      shown = Math.min(POLISHED.length, shown + POLISH_CHARS_PER_STEP);
      set({ text: POLISHED.slice(0, shown) });
      if (shown < POLISHED.length) return;
      if (ticker !== null) window.clearInterval(ticker);
      ticker = null;
      set({ phase: 'inserting', text: POLISHED });
      const insert: VoiceInsert = { session: state.session, text: POLISHED, tab: state.tab };
      for (const listener of insertListeners) listener(insert);
      set({ phase: 'done', isPolished: true });
      settle('done', DONE_MS);
    }, POLISH_STEP_MS);
  };

  const finishRecording = () => {
    stopAll();
    set({ phase: 'transcribing', level: 0, text: HEARD });
    later(TRANSCRIBE_MS, () => {
      if (scenario === 'fail') {
        set({
          phase: 'failed',
          failure: {
            reason: 'service',
            code: 'voice_not_configured',
            message: 'voice input is not set up',
            params: { part: 'llm' },
          },
        });
        return;
      }
      polish();
    });
  };

  const record = (tab: string | null) => {
    stopAll();
    const started = Date.now();
    set({
      ...IDLE_STATE,
      session: crypto.randomUUID(),
      phase: 'recording',
      target: 'composer',
      tab,
    });
    ticker = window.setInterval(() => {
      const elapsedMs = Date.now() - started;
      const heard = Math.floor((elapsedMs / RECORD_MS) * HEARD.length);
      set({ level: speechLevel(elapsedMs), elapsedMs, text: HEARD.slice(0, heard) || null });
    }, LEVEL_EVERY_MS);
    later(RECORD_MS, finishRecording);
  };

  return {
    async toggle(tab) {
      if (access.microphone === 'denied') {
        set({
          ...IDLE_STATE,
          phase: 'failed',
          target: 'composer',
          tab,
          failure: { reason: 'microphone_denied', code: null, message: null, params: {} },
        });
      } else if (state.phase === 'recording') finishRecording();
      else if (!isActivePhase(state.phase)) record(tab);
      return state;
    },
    async cancel() {
      stopAll();
      if (isActivePhase(state.phase)) {
        set({ phase: 'cancelled', level: 0 });
        settle('cancelled', CANCELLED_MS);
      } else if (state.phase === 'failed') set({ ...IDLE_STATE });
    },
    state: async () => state,
    access: async () => access,
    requestMicrophone: async () => access,
    onState(listener) {
      stateListeners.add(listener);
      return () => stateListeners.delete(listener);
    },
    onInsert(listener) {
      insertListeners.add(listener);
      return () => insertListeners.delete(listener);
    },
    onAccess: () => () => {},
  };
}
