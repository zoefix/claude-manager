import { create } from 'zustand';
import { currentLanguage, i18n } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import type { HostBridge } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import { isWindows } from '@/lib/platform';
import { announce } from '@/ui/LiveRegion';
import { showToast, type ToastMessage } from '@/ui/Toast';
import { failureText } from './failureText';
import { polishReason } from './polishReason';
import { voiceBridge } from './voiceBridge';
import {
  composerAtStart,
  focusedComposer,
  type InsertOutcome,
  insertIntoComposer,
  insertIntoDraft,
  isComposerMounted,
} from './voiceComposers';
import {
  IDLE_STATE,
  isActivePhase,
  MAX_ID_CHARS,
  UNKNOWN_ACCESS,
  type VoiceAccess,
  type VoiceFailure,
  type VoiceInsert,
  type VoicePhase,
  type VoiceState,
} from './voiceState';

// The one voice session the shell runs at a time, as this window sees it, and the message box it
// belongs to. A session into one of these boxes has no capsule: the box's microphone shows it, and
// what goes wrong is said here.

interface VoiceSessionStore {
  state: VoiceState;
  access: VoiceAccess;
  /**
   * The draft key of the box the current or last session fills, whether or not it is on the page
   * now; null for a session the hotkey started with no box on the page.
   */
  owner: string | null;
}

export const useVoiceSession = create<VoiceSessionStore>(() => ({
  state: IDLE_STATE,
  access: UNKNOWN_ACCESS,
  owner: null,
}));

let stopListening: (() => void) | null = null;
let host: HostBridge | null = null;
/** The box whose microphone was pressed, until its session says so itself. */
let pressedBy: string | null = null;

const PHASE_ORDER: Readonly<Record<VoicePhase, number>> = {
  idle: 0,
  recording: 1,
  transcribing: 2,
  polishing: 3,
  inserting: 4,
  done: 5,
  failed: 5,
  cancelled: 5,
};

/** Starts following the shell's voice events, once for the window. */
export function listenToVoice(nextHost: HostBridge): void {
  host = nextHost;
  if (stopListening) return;
  const bridge = voiceBridge();
  // Allowed in the system settings meanwhile: read again whenever the window comes back.
  const onReturn = () => {
    if (document.visibilityState === 'visible') void refreshVoiceAccess();
  };
  window.addEventListener('focus', onReturn);
  document.addEventListener('visibilitychange', onReturn);
  const stops = [
    bridge.onState(applyState),
    bridge.onInsert(receiveInsert),
    bridge.onAccess((access) => useVoiceSession.setState({ access })),
    watchEscape(),
    () => window.removeEventListener('focus', onReturn),
    () => document.removeEventListener('visibilitychange', onReturn),
  ];
  stopListening = () => {
    for (const stop of stops) stop();
  };
  void bridge.state().then(
    (state) => state && applyState(state),
    () => {},
  );
  void refreshVoiceAccess();
}

/** Esc drops the session before anything else in the window hears it (stopping Claude's turn). */
function onEscape(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || event.isComposing || event.keyCode === 229) return;
  event.preventDefault();
  event.stopPropagation();
  void cancelVoice();
}

/** Takes Esc while a session into a message box runs, wherever that box is now. */
function watchEscape(): () => void {
  let isWatching = false;
  const sync = ({ state }: VoiceSessionStore) => {
    const should = state.target === 'composer' && isActivePhase(state.phase);
    if (should === isWatching) return;
    isWatching = should;
    if (should) window.addEventListener('keydown', onEscape, true);
    else window.removeEventListener('keydown', onEscape, true);
  };
  sync(useVoiceSession.getState());
  const unsubscribe = useVoiceSession.subscribe(sync);
  return () => {
    unsubscribe();
    window.removeEventListener('keydown', onEscape, true);
  };
}

/** Tests: stops following and forgets everything. */
export function resetVoiceSession(): void {
  stopListening?.();
  stopListening = null;
  host = null;
  pressedBy = null;
  useVoiceSession.setState({ state: IDLE_STATE, access: UNKNOWN_ACCESS, owner: null });
}

export async function refreshVoiceAccess(): Promise<void> {
  try {
    useVoiceSession.setState({ access: await voiceBridge().access() });
  } catch {
    // Unknown stays unknown: the button stays usable and the shell says what is wrong.
  }
}

/** The microphone button of the box `key` names: starts a session into it, or ends the recording. */
export async function toggleVoice(key: string): Promise<void> {
  // Only a press that starts a session names its box; stopping one leaves the box it had.
  const isStart = !isActivePhase(useVoiceSession.getState().state.phase);
  if (isStart) pressedBy = key;
  try {
    // A key too long for the shell still finds its box: it was the one pressed.
    const next = await voiceBridge().toggle(key.length <= MAX_ID_CHARS ? key : null);
    if (next) applyAnswer(next);
  } catch (error) {
    const text = describeError(toApiError(error), currentLanguage());
    showToast({ title: text.title, description: text.hint || undefined, tone: 'error' });
  } finally {
    if (isStart) pressedBy = null;
  }
}

export async function cancelVoice(): Promise<void> {
  try {
    await voiceBridge().cancel();
  } catch {
    // Already over.
  }
}

export async function requestMicrophone(): Promise<void> {
  try {
    useVoiceSession.setState({ access: await voiceBridge().requestMicrophone() });
  } catch (error) {
    showToast({ title: describeError(toApiError(error), currentLanguage()).title, tone: 'error' });
  }
}

/** A command's answer: events that already told of a later step of the same session win. */
function applyAnswer(next: VoiceState): void {
  const { state } = useVoiceSession.getState();
  if (next.session === state.session && PHASE_ORDER[next.phase] < PHASE_ORDER[state.phase]) return;
  applyState(next);
}

function applyState(next: VoiceState): void {
  const { state: previous, owner } = useVoiceSession.getState();
  let nextOwner = owner;
  if (next.session !== null && next.session !== previous.session) {
    // The tab the shell hands back, else the box pressed, else the box the hotkey found.
    nextOwner = next.target === 'composer' ? (next.tab ?? pressedBy ?? composerAtStart()) : null;
    pressedBy = null;
  }
  useVoiceSession.setState({ state: next, owner: nextOwner });
  if (next.target !== 'composer' || next.phase === previous.phase) return;
  if (next.phase === 'recording') announce(i18n.t('voice.announce.recording'));
  else if (next.phase === 'cancelled') announce(i18n.t('voice.announce.cancelled'));
  else if (next.phase === 'failed') showFailure(next.failure, next.text);
  else if (next.phase === 'done' && next.polishError !== null) {
    const language = currentLanguage();
    showToast({
      title: i18n.t('voice.notice.notPolished'),
      description: polishReason(next.polishError, i18n.getFixedT(language)) ?? undefined,
      tone: 'warn',
    });
  }
}

const NOTICES = {
  missing: 'voice.notice.noBox',
  readOnly: 'voice.notice.readOnly',
  tooLong: 'voice.notice.tooLong',
  stored: 'voice.notice.stored',
} as const;

/**
 * The result goes to the box its session belongs to: on the page at its caret, else into its tab's
 * draft, said with a notice. Only a session with no box of its own falls to the box with the caret.
 */
function insertTarget(insert: VoiceInsert): { key: string | null; isNamed: boolean } {
  const named = insert.tab ?? useVoiceSession.getState().owner;
  return named === null
    ? { key: focusedComposer(), isNamed: false }
    : { key: named, isNamed: true };
}

function receiveInsert(insert: VoiceInsert): void {
  const { key, isNamed } = insertTarget(insert);
  let outcome: InsertOutcome = 'missing';
  if (key !== null && isComposerMounted(key)) outcome = insertIntoComposer(key, insert.text);
  else if (key !== null && isNamed) outcome = insertIntoDraft(key, insert.text);
  if (outcome === 'inserted') {
    announce(i18n.t('voice.announce.inserted'));
    return;
  }
  if (outcome === 'empty') return;
  const tone = outcome === 'stored' ? 'neutral' : 'warn';
  showToast(withCopy({ title: i18n.t(NOTICES[outcome]), tone }, insert.text));
}

/** Offers the text on the clipboard, where it would otherwise be lost. */
function withCopy(message: ToastMessage, text: string | null): ToastMessage {
  const bridge = host;
  if (!text || !bridge) return message;
  return {
    ...message,
    action: {
      label: i18n.t('voice.notice.copy'),
      onAction: () =>
        void bridge.copyText(text).then(
          () => showToast({ title: i18n.t('voice.notice.copied'), tone: 'success' }),
          () => {},
        ),
    },
  };
}

function showFailure(failure: VoiceFailure | null, text: string | null): void {
  const language = currentLanguage();
  const { title, hint } = failureText(failure, i18n.getFixedT(language), language);
  const reason = failure?.reason;
  if (reason === 'microphone_denied') {
    showToast({
      title,
      tone: 'warn',
      action: {
        label: i18n.t(
          isWindows() ? 'voice.failure.windows.openSettings' : 'voice.failure.openSettings',
        ),
        onAction: requestMicrophone,
      },
    });
    return;
  }
  const tone =
    reason === 'microphone_requested' ? 'neutral' : reason === 'service' ? 'error' : 'warn';
  showToast(withCopy({ title, description: hint || undefined, tone }, text));
}
