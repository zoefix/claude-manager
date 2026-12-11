// What the desktop shell says about voice input (docs/voice-input.md, 〈殼與介面之間〉), checked
// field by field: an unknown phase drops the whole message, a malformed field falls back to its
// empty value, and every text is capped.

export const VOICE_PHASES = [
  'idle',
  'recording',
  'transcribing',
  'polishing',
  'inserting',
  'done',
  'failed',
  'cancelled',
] as const;

export type VoicePhase = (typeof VOICE_PHASES)[number];

export const VOICE_FAILURES = [
  'microphone_requested',
  'microphone_denied',
  'microphone_missing',
  'microphone_silent',
  'microphone_failed',
  'service',
  'secure_input',
  'elevated_target',
  'target_gone',
  'accessibility_denied',
  'paste_failed',
] as const;

export type VoiceFailureReason = (typeof VOICE_FAILURES)[number];

export interface VoiceFailure {
  /** `null` for a reason this window does not know yet. */
  reason: VoiceFailureReason | null;
  code: string | null;
  message: string | null;
  params: Record<string, string>;
}

export interface VoiceState {
  session: string | null;
  phase: VoicePhase;
  /** `composer`: one of this window's message boxes; `app`: pasted into another app. */
  target: 'composer' | 'app' | null;
  tab: string | null;
  /** 0–1 while recording. */
  level: number;
  elapsedMs: number;
  text: string | null;
  isPolished: boolean | null;
  polishError: string | null;
  failure: VoiceFailure | null;
}

export interface VoiceInsert {
  session: string | null;
  text: string;
  tab: string | null;
}

export type MicrophoneAccess = 'granted' | 'denied' | 'notDetermined' | 'restricted' | 'unknown';

export interface VoiceAccess {
  microphone: MicrophoneAccess;
  accessibility: 'granted' | 'denied' | 'notNeeded' | 'unknown';
  hotkey: 'off' | 'active' | 'invalid' | 'needsAccessibility' | 'failed' | 'unknown';
}

/** The longest text a message box takes (`MAX_PROMPT_CHARS`); more is cut. */
export const MAX_VOICE_TEXT = 200_000;
/** The longest `tab` the shell takes back (`MAX_TAB_CHARS`). */
export const MAX_ID_CHARS = 128;
const MAX_MESSAGE_CHARS = 2_000;
const MAX_PARAMS = 16;

export const IDLE_STATE: VoiceState = {
  session: null,
  phase: 'idle',
  target: null,
  tab: null,
  level: 0,
  elapsedMs: 0,
  text: null,
  isPolished: null,
  polishError: null,
  failure: null,
};

const phases: ReadonlySet<string> = new Set(VOICE_PHASES);
const failures: ReadonlySet<string> = new Set(VOICE_FAILURES);

type Raw = Record<string, unknown>;

function record(value: unknown): Raw | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Raw)
    : null;
}

function shortText(value: unknown, max: number): string | null {
  if (typeof value !== 'string' || value === '') return null;
  return value.length > max ? value.slice(0, max) : value;
}

function id(value: unknown): string | null {
  return typeof value === 'string' && value !== '' && value.length <= MAX_ID_CHARS ? value : null;
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[], fallback: T): T {
  return typeof value === 'string' && (allowed as readonly string[]).includes(value)
    ? (value as T)
    : fallback;
}

function params(value: unknown): Record<string, string> {
  const raw = record(value);
  if (!raw) return {};
  const kept: Record<string, string> = {};
  for (const [key, text] of Object.entries(raw).slice(0, MAX_PARAMS)) {
    const checked = shortText(text, MAX_MESSAGE_CHARS);
    if (checked !== null && key.length <= MAX_ID_CHARS) kept[key] = checked;
  }
  return kept;
}

function failure(value: unknown): VoiceFailure | null {
  const raw = record(value);
  if (!raw) return null;
  return {
    reason:
      typeof raw.reason === 'string' && failures.has(raw.reason)
        ? (raw.reason as VoiceFailureReason)
        : null,
    code: id(raw.code),
    message: shortText(raw.message, MAX_MESSAGE_CHARS),
    params: params(raw.params),
  };
}

function unit(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

function milliseconds(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0) return 0;
  return Math.min(value, 24 * 3_600_000);
}

/** A `voice://state` payload, or null when it says nothing this window can use. */
export function parseVoiceState(value: unknown): VoiceState | null {
  const raw = record(value);
  if (!raw || typeof raw.phase !== 'string' || !phases.has(raw.phase)) return null;
  const phase = raw.phase as VoicePhase;
  const target = raw.target === 'composer' || raw.target === 'app' ? raw.target : null;
  return {
    session: id(raw.session),
    phase,
    target,
    tab: id(raw.tab),
    level: phase === 'recording' ? unit(raw.level) : 0,
    elapsedMs: milliseconds(raw.elapsedMs),
    text: shortText(raw.text, MAX_VOICE_TEXT),
    isPolished: typeof raw.isPolished === 'boolean' ? raw.isPolished : null,
    polishError: shortText(raw.polishError, MAX_MESSAGE_CHARS),
    failure: phase === 'failed' ? (failure(raw.failure) ?? emptyFailure()) : null,
  };
}

function emptyFailure(): VoiceFailure {
  return { reason: null, code: null, message: null, params: {} };
}

/** A `voice://insert` payload; null without text to put in. */
export function parseVoiceInsert(value: unknown): VoiceInsert | null {
  const raw = record(value);
  if (!raw) return null;
  const text = shortText(raw.text, MAX_VOICE_TEXT);
  if (text === null || text.trim() === '') return null;
  return { session: id(raw.session), text, tab: id(raw.tab) };
}

/** `voice_permissions` and `voice://access`; anything unreadable counts as unknown. */
export function parseVoiceAccess(value: unknown): VoiceAccess {
  const raw = record(value) ?? {};
  return {
    microphone: oneOf(
      raw.microphone,
      ['granted', 'denied', 'notDetermined', 'restricted', 'unknown'],
      'unknown',
    ),
    accessibility: oneOf(
      raw.accessibility,
      ['granted', 'denied', 'notNeeded', 'unknown'],
      'unknown',
    ),
    hotkey: oneOf(
      raw.hotkey,
      ['off', 'active', 'invalid', 'needsAccessibility', 'failed', 'unknown'],
      'unknown',
    ),
  };
}

export const UNKNOWN_ACCESS: VoiceAccess = {
  microphone: 'unknown',
  accessibility: 'unknown',
  hotkey: 'unknown',
};

/** A session that holds the microphone or works on what it heard. */
export function isActivePhase(phase: VoicePhase): boolean {
  return (
    phase === 'recording' ||
    phase === 'transcribing' ||
    phase === 'polishing' ||
    phase === 'inserting'
  );
}

/** Whether the microphone cannot be used until the person allows it in the system settings. */
export function isMicrophoneBlocked(access: VoiceAccess): boolean {
  return access.microphone === 'denied' || access.microphone === 'restricted';
}
