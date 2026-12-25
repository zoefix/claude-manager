// The person's actions on a tab on the daemon's engine, one `chat.command` or
// `chat.desktopCommand` each, under a key of its own (`protocol.md`, 指令). What the daemon then
// does comes back through the watch; what it refuses is said in the conversation.

import type {
  ApiError,
  CardAnswer,
  ChatAction,
  ChatCommandResult,
  ClaudeEngine,
  DesktopAction,
  PermissionModeId,
} from '@/gen/proto';
import { i18n } from '@/i18n';
import { toApiError } from '@/ipc/errors';
import { type ChatItem, isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { noteRecordChange } from '../hosting/recordSignals';
import type { PermissionOption } from '../permission/suggestions';
import type { PlanFollowMode } from '../plan/planFollowUp';
import { sayAnsweredBefore } from './answeredElsewhere';
import { RETRY, SKIP_QUESTIONS } from './chatContract';
import { actionKey, isDisconnected, linkOf, onCurrentChat, whenBack } from './daemonLink';
import { addLocalNotice } from './daemonState';
import { changeDaemonChat } from './daemonStore';
import { type NotSent, whyNotSent } from './notSent';
import { answersShown, questionAnswersOf } from './questionAnswers';

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

/** `isUnsure`: the connection dropped under it, and the daemon may have done it all the same. */
export type Outcome = { result: ChatCommandResult } | { error: ApiError; isUnsure: boolean };

/**
 * Sends one action, and says what became of it; a tab with no conversation refuses it. One that
 * was unsure goes again under the `key` it had, so that it is done once.
 */
export async function tryCommand(
  tabId: string,
  kind: string,
  action: ChatAction,
  key = actionKey(kind),
): Promise<Outcome> {
  const link = linkOf(tabId);
  if (!link) {
    const error = { code: 'not_found', message: 'the tab shows no conversation' } as const;
    return { error, isUnsure: false };
  }
  let wasDropped = false;
  try {
    const result = await onCurrentChat(link, async (chat) => {
      // With no connection to begin with, nothing goes.
      const isConnected = link.client.connectionState() === 'connected';
      try {
        return await link.calls.command({
          chat,
          key,
          action,
          ...(link.viewer ? { viewer: link.viewer } : {}),
        });
      } catch (error) {
        wasDropped ||= isConnected && isDisconnected(error);
        throw error;
      }
    });
    return { result };
  } catch (failure) {
    const error = toApiError(failure);
    // A conversation that is busy looked for the key first: it was not done before.
    return { error, isUnsure: wasDropped && error.code !== 'busy' };
  }
}

/**
 * Sends one action whose answer is all that is left of what it asked for: when the connection
 * drops under it, it goes again under its key each time that is back, until the daemon answers.
 * Refused then it stays unsure: a daemon that stopped in between knows no key it took before.
 */
export async function commandUntilHeard(
  tabId: string,
  kind: string,
  action: ChatAction,
): Promise<Outcome> {
  const link = linkOf(tabId);
  const key = actionKey(kind);
  let outcome = await tryCommand(tabId, kind, action, key);
  if (!link || 'result' in outcome || !outcome.isUnsure) return outcome;
  while ('error' in outcome && isDisconnected(outcome.error) && (await whenBack(link))) {
    outcome = await tryCommand(tabId, kind, action, key);
  }
  return 'error' in outcome ? { ...outcome, isUnsure: true } : outcome;
}

/** Says in the conversation why the daemon would not take a message. */
export function noteRefusal(tabId: string, error: ApiError): void {
  const { notify } = useChatStore.getState();
  const isInTerminal = error.code === 'busy' && error.params?.reason === 'inTerminal';
  if (isInTerminal) notify(tabId, 'submit_blocked', 'dialog');
  else notify(tabId, 'submit_failed', whyNotSent(error));
}

/** Sends one action; null when it was refused or could not go. */
export async function command(
  tabId: string,
  kind: string,
  action: ChatAction,
): Promise<ChatCommandResult | null> {
  const outcome = await tryCommand(tabId, kind, action);
  return 'result' in outcome ? outcome.result : null;
}

/**
 * Sends one of the desktop's own actions; its key, by which `ChatDesktop.outcomes` later says
 * what the CLI made of it, or null when it did not go.
 */
export async function sendDesktop(
  tabId: string,
  kind: string,
  action: DesktopAction,
): Promise<string | null> {
  const link = linkOf(tabId);
  if (!link) return null;
  const key = actionKey(kind);
  try {
    await onCurrentChat(link, (chat) => link.calls.desktopCommand({ chat, key, action }));
    return key;
  } catch {
    return null;
  }
}

/** Sends one of the desktop's own actions, and says what the daemon answered. */
export async function tryDesktop(
  tabId: string,
  kind: string,
  action: DesktopAction,
): Promise<{ key: string } | { error: ApiError }> {
  const link = linkOf(tabId);
  if (!link) return { error: { code: 'not_found', message: 'the tab shows no conversation' } };
  const key = actionKey(kind);
  try {
    await onCurrentChat(link, (chat) => link.calls.desktopCommand({ chat, key, action }));
    return { key };
  } catch (error) {
    return { error: toApiError(error) };
  }
}

/** Sends one of the desktop's own actions; false when it did not go. */
export async function desktopCommand(
  tabId: string,
  kind: string,
  action: DesktopAction,
): Promise<boolean> {
  return (await sendDesktop(tabId, kind, action)) !== null;
}

function requestOf(tabId: string, itemId: string): RequestItem | null {
  const item = useChatStore.getState().chats[tabId]?.items.find((each) => each.id === itemId);
  return item?.kind === 'request' ? item : null;
}

/**
 * An answer that did not go: the card waits again, and the conversation says so. One to a card
 * that waited too long went nowhere: the card moved to the terminal, which asks it now.
 */
function answerFailed(tabId: string, itemId: string, isExpired: boolean): void {
  const about: NotSent = 'answer';
  changeDaemonChat(tabId, (state) => {
    const { [itemId]: _gone, ...answering } = state.answering;
    const waiting = { ...state, answering };
    return isExpired
      ? addLocalNotice(waiting, 'answer_expired', '')
      : addLocalNotice(waiting, 'submit_failed', about);
  });
}

async function answer(tabId: string, itemId: string, given: CardAnswer): Promise<void> {
  noteRecordChange(tabId, true);
  const outcome = await tryCommand(tabId, 'answer', {
    kind: 'answer',
    card: itemId,
    answer: given,
  });
  if ('error' in outcome) {
    const { code, params } = outcome.error;
    answerFailed(tabId, itemId, code === 'busy' && params?.reason === 'expired');
  } else if (outcome.result.outcome === 'alreadyAnswered') {
    // Another viewer answered first: the card shows their answer as the daemon sends it.
    sayAnsweredBefore(given, outcome.result.item);
  }
}

/** A stop that did not go is said, as long as the conversation still shows Claude at work. */
export function stop(tabId: string): void {
  const about: NotSent = 'stop';
  void tryCommand(tabId, 'stop', { kind: 'stop' }).then((outcome) => {
    if ('result' in outcome) return;
    const store = useChatStore.getState();
    if (isBusy(store.chats[tabId])) store.notify(tabId, 'submit_failed', about);
  });
}

/** Whether the daemon sends a message that did not go in again. */
export function canRetry(tabId: string): boolean {
  return linkOf(tabId)?.capabilities.includes(RETRY) === true;
}

/** Whether the daemon takes a question card skipped; the app's own engine always does. */
export function canSkipQuestions(tabId: string): boolean {
  return linkOf(tabId)?.capabilities.includes(SKIP_QUESTIONS) === true;
}

/** Allows or refuses a permission, refuses or skips a question, or answers a plan. */
export function answerRequest(
  tabId: string,
  itemId: string,
  decision: 'allow' | 'allow_session' | 'deny',
  message?: string,
): void {
  const item = requestOf(tabId, itemId);
  // A question can only be skipped, and only where the daemon takes that: else it waits.
  if (item?.request === 'question' && (decision !== 'deny' || !canSkipQuestions(tabId))) return;
  const state = decision === 'deny' ? 'denied' : 'allowed';
  useChatStore.getState().setRequest(tabId, itemId, state, message);
  if (item?.request === 'plan') {
    void answer(tabId, itemId, {
      kind: 'plan',
      decision:
        decision === 'deny'
          ? { kind: 'keepPlanning', note: message ?? '' }
          : // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
            { kind: 'approve', then: (item.planMode ?? 'default') as PermissionModeId },
    });
    return;
  }
  if (item?.request === 'question') {
    const skipped = { kind: 'question', answers: [], isSkipped: true } as CardAnswer;
    void answer(tabId, itemId, skipped);
    return;
  }
  void answer(tabId, itemId, {
    kind: 'permission',
    decision: decision === 'allow_session' ? 'allowSession' : decision,
    ...(decision === 'deny' && message ? { note: message } : {}),
  });
}

export function approvePlan(tabId: string, itemId: string, mode: PlanFollowMode): void {
  useChatStore.getState().setRequest(tabId, itemId, 'allowed');
  // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
  void answer(tabId, itemId, { kind: 'plan', decision: { kind: 'approve', then: mode } });
}

export function answerWithOption(
  tabId: string,
  itemId: string,
  option: PermissionOption,
  label: string,
): void {
  useChatStore.getState().setRequest(tabId, itemId, 'allowed', label);
  void answer(tabId, itemId, { kind: 'permission', decision: 'allow', option: option.index });
}

/** Answers a question card: `answers` by question text, as the card words them. */
export function answerQuestion(
  tabId: string,
  itemId: string,
  answers: Readonly<Record<string, string>>,
): void {
  const input = requestOf(tabId, itemId)?.input;
  const shown = answersShown(input, answers, i18n.t('chat.question.answered'));
  useChatStore.getState().setRequest(tabId, itemId, 'allowed', shown);
  void answer(tabId, itemId, { kind: 'question', answers: questionAnswersOf(input, answers) });
}

/**
 * Starts or skips the sub-session a card asks for. A skip reads as done at once; a start waits on
 * the card until the daemon says it started, or why it could not.
 */
export function answerSubSession(tabId: string, itemId: string, isStarted: boolean): void {
  const item = requestOf(tabId, itemId);
  if (item?.request !== 'session' || item.state !== 'pending' || item.isAnswering) return;
  useChatStore.getState().setRequest(tabId, itemId, isStarted ? 'pending' : 'denied');
  void answer(tabId, itemId, { kind: 'subSession', isStarted });
}

/** Hands the card to the CLI's own dialog in the terminal (`Answer{Terminal}`). */
export function answerInTerminal(tabId: string, itemId: string): void {
  useChatStore.getState().setRequest(tabId, itemId, 'moved');
  void answer(tabId, itemId, { kind: 'terminal' });
}

/** Sends a mode switch: what the daemon refused it with, or null once it took it. */
export async function setMode(tabId: string, mode: PermissionModeId): Promise<ApiError | null> {
  const action = { kind: 'setMode', mode, confirmDangerous: mode === 'bypass' } as const;
  const outcome = await tryCommand(tabId, 'mode', action);
  return 'error' in outcome ? outcome.error : null;
}

export async function setModel(tabId: string, model: string): Promise<boolean> {
  return (await command(tabId, 'model', { kind: 'setModel', model })) !== null;
}

export async function setEffort(tabId: string, level: string): Promise<boolean> {
  return (await command(tabId, 'effort', { kind: 'setEffort', level })) !== null;
}

/** Goes on with another sign-in, or with the account's own again; refused as a start would be. */
export function setEngine(tabId: string, engine: ClaudeEngine | null) {
  return tryDesktop(tabId, 'engine', { kind: 'setEngine', ...(engine ? { engine } : {}) });
}
