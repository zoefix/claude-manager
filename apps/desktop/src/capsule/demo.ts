import {
  IDLE_STATE,
  VOICE_FAILURES,
  type VoiceFailureReason,
  type VoiceState,
} from '@/features/voice/voiceState';
import { ACTION_EVENT, STATE_EVENT } from './capsuleShell';

// Development only: the capsule in a browser, pushed the states the shell would push. It plays a
// whole session over and over; `?phase=recording` (or transcribing, polishing, done, cancelled,
// failed) stays on one step, `&failure=service` picks the failure card's reason, `&level=0.7`
// holds the voice at one level, `&still` pushes the step once, `&frame` outlines the window and
// `&backdrop=page` puts a plain page behind it instead of the wallpaper.

const HEARD = '嗯 幫我把 useVoice 這個 hook 改成非同步的 然後加一個單元測試 不要改動現有的介面';
const POLISHED =
  '把 `useVoice` hook 改成非同步。\n\n- 改用 async／await 寫法\n- 加上單元測試\n\n限制：不要改動現有的介面。';
const TICK_MS = 50;
const PASTE_FAILURES: ReadonlySet<VoiceFailureReason> = new Set([
  'secure_input',
  'elevated_target',
  'target_gone',
  'accessibility_denied',
  'paste_failed',
]);

type Step = { phase: VoiceState['phase']; ms: number };

const FIXED = ['recording', 'transcribing', 'polishing', 'done', 'cancelled', 'failed'] as const;

const SESSION: readonly Step[] = [
  { phase: 'recording', ms: 3_600 },
  { phase: 'transcribing', ms: 900 },
  { phase: 'polishing', ms: 2_200 },
  { phase: 'done', ms: 1_400 },
  { phase: 'idle', ms: 900 },
];

function speechLevel(milliseconds: number, held: number | null): number {
  if (held !== null) return held;
  const seconds = milliseconds / 1000;
  const syllables =
    Math.abs(Math.sin(seconds * 8.3)) * 0.55 + Math.abs(Math.sin(seconds * 3.1)) * 0.3;
  const words = Math.sin(seconds * 1.7) > -0.5 ? 1 : 0.15;
  return Math.min(1, (syllables + Math.random() * 0.18) * words);
}

function failureOf(reason: VoiceFailureReason): VoiceState['failure'] {
  return reason === 'service'
    ? { reason, code: 'voice_unreachable', message: 'unreachable', params: { part: 'llm' } }
    : { reason, code: null, message: null, params: {} };
}

/** The state `ms` into a step of the session `session`. */
function stateAt(
  phase: VoiceState['phase'],
  ms: number,
  total: number,
  session: string,
  failure: VoiceFailureReason,
  held: number | null,
): VoiceState {
  const share = total > 0 ? Math.min(1, ms / total) : 1;
  const base = { ...IDLE_STATE, session, phase, target: 'app' as const };
  switch (phase) {
    case 'idle':
      return IDLE_STATE;
    case 'recording':
      return {
        ...base,
        level: speechLevel(ms, held),
        elapsedMs: ms,
        text: HEARD.slice(0, Math.floor(share * HEARD.length)),
      };
    case 'transcribing':
      return { ...base, text: HEARD };
    case 'polishing':
      return { ...base, text: POLISHED.slice(0, Math.max(1, Math.floor(share * POLISHED.length))) };
    case 'done':
      return { ...base, text: POLISHED, isPolished: true };
    case 'failed':
      // A paste that did not happen keeps the words; a recording that failed has none.
      return {
        ...base,
        text: PASTE_FAILURES.has(failure) ? POLISHED : null,
        failure: failureOf(failure),
      };
    default:
      return base;
  }
}

export function startDemo(params: URLSearchParams): void {
  const page = document.documentElement;
  page.toggleAttribute('data-preview', true);
  page.toggleAttribute('data-frame', params.has('frame'));
  const backdrop = params.get('backdrop');
  if (backdrop) page.dataset.backdrop = backdrop;
  const levelParam = Number.parseFloat(params.get('level') ?? '');
  const held = Number.isFinite(levelParam) ? Math.min(1, Math.max(0, levelParam)) : null;
  const push = (state: VoiceState) => {
    window.__cmVoiceState = state;
    window.dispatchEvent(new CustomEvent(STATE_EVENT, { detail: state }));
  };
  const asked = params.get('failure');
  const failure = (VOICE_FAILURES as readonly string[]).includes(asked ?? '')
    ? (asked as VoiceFailureReason)
    : 'secure_input';
  const asks = params.get('phase') ?? '';
  const fixed = (FIXED as readonly string[]).includes(asks) ? (asks as VoiceState['phase']) : null;

  let isDismissed = false;
  window.addEventListener(ACTION_EVENT, () => {
    isDismissed = true;
    push(IDLE_STATE);
  });

  let session = crypto.randomUUID();
  // One state, pushed once, for a still picture: `&at=2000` is how far into the step.
  if (fixed && params.has('still')) {
    const at = Number.parseInt(params.get('at') ?? '', 10);
    push(stateAt(fixed, Number.isFinite(at) ? at : 2_000, 4_000, session, failure, held));
    return;
  }
  let step = 0;
  let inStep = 0;
  window.setInterval(() => {
    if (fixed) {
      if (isDismissed) return;
      inStep += TICK_MS;
      // A step that ends by fading out starts over, so it can be looked at.
      if ((fixed === 'done' || fixed === 'cancelled') && inStep > 1_800) {
        inStep = 0;
        session = crypto.randomUUID();
        push(IDLE_STATE);
        return;
      }
      push(stateAt(fixed, inStep, 4_000, session, failure, held));
      return;
    }
    const current = SESSION[step] ?? SESSION[0];
    if (!current) return;
    push(stateAt(current.phase, inStep, current.ms, session, failure, held));
    inStep += TICK_MS;
    if (inStep < current.ms) return;
    inStep = 0;
    step = (step + 1) % SESSION.length;
    if (step === 0) session = crypto.randomUUID();
  }, TICK_MS);
}
