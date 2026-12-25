// A message the connection to the daemon dropped under: whether the daemon has it is known only once
// it is back, which is then asked (`sendState.ts`). From the box, the words are in it again
// meanwhile (`ComposerDraft.unsure`), and leave it by themselves once the daemon has them. What a
// button sent stands in its notice alone. Sent again as it was, a message goes under the key it
// went with, which the daemon does once.
import { i18n } from '@/i18n';
import { showToast } from '@/ui/Toast';
import {
  type ComposerDraft,
  dropUnsure,
  EMPTY_DRAFT,
  isSameDraft,
  markUnsure,
  readDraft,
  type UnsureSend,
  unsureSendOf,
  type Went,
} from '../draft/draftStore';
import { isAgentCommand } from '../slash/agentCommand';
import { tabProvider } from '../tabProvider';
import { putBack } from './backInBox';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import type { NotSent } from './notSent';
import { type Fate, type Found, fateOf, foundIn, isFound } from './sendState';
import { notePress, noteUnsure, pressesOf, settleBoxNotice, settlePress } from './unsureNotices';

const settleBox = (tabId: string, why: NotSent | null) =>
  changeDaemonChat(tabId, (state) => settleBoxNotice(state, why));

/** Puts the message back in the box, which knows from now on that it may have gone. */
export function keepUnsure(tabId: string, draft: ComposerDraft, went: Went): void {
  const idsOf = (held: readonly { id: string }[]) => held.map(({ id }) => id);
  const { key, sent, at, epoch } = went;
  const { text, images, files } = draft;
  const own = { text, images: idsOf(images), files: idsOf(files) };
  putBack(tabId, { ...draft, unsure: { key, sent, at, epoch, ...own } });
  changeDaemonChat(tabId, noteUnsure);
}

const SAID = {
  queued: { alone: 'chat.notSent.queued', withRest: 'chat.notSent.queuedRest' },
  sent: { alone: 'chat.notSent.arrived', withRest: 'chat.notSent.arrivedRest' },
} as const;

/** The daemon has the box's message: that leaves the box, and what was added since stays. */
function leaveBox(tabId: string, found: Found): void {
  dropUnsure(tabId);
  settleBox(tabId, null);
  const { alone, withRest } = SAID[found];
  const isEmpty = isSameDraft(readDraft(tabId), EMPTY_DRAFT);
  showToast({ title: i18n.t(isEmpty ? alone : withRest), leavesBoxFree: true });
}

/** Where the daemon cannot tell, words that show nowhere did not go; a command may never show. */
const isUnclear = (tabId: string, fate: Fate, { sent }: Went) =>
  fate === 'unknown' && isAgentCommand(tabProvider(tabId), sent);

async function askOfBox(tabId: string, unsure: UnsureSend): Promise<void> {
  const fate = await fateOf(tabId, unsure);
  // Found, sent again or let go meanwhile.
  if (fate === 'pending' || readDraft(tabId).unsure !== unsure) return;
  if (isFound(fate)) {
    leaveBox(tabId, fate);
    return;
  }
  if (fate === 'withdrawn') markUnsure(tabId, null);
  if (fate === 'missing') markUnsure(tabId, { ...unsure, isMissing: true });
  const why = fate === 'withdrawn' ? fate : 'disconnected';
  settleBox(tabId, isUnclear(tabId, fate, unsure) ? 'unsureStill' : why);
}

async function askOfPress(tabId: string, went: Went): Promise<void> {
  const fate = await fateOf(tabId, went);
  if (fate === 'pending') return;
  const why = isUnclear(tabId, fate, went) ? 'unsureStill' : 'pressAgain';
  const didNotGo = fate === 'missing' || fate === 'unknown';
  changeDaemonChat(tabId, (state) => settlePress(state, went, didNotGo ? why : null));
}

/**
 * Looks for the messages that may have gone, after each word of the daemon's. `isBack`: the
 * conversation was just opened again, so what does not show is asked after.
 */
export function settleUnsure(tabId: string, isBack: boolean): void {
  for (const went of pressesOf(daemonChatOf(tabId))) {
    if (foundIn(tabId, went)) changeDaemonChat(tabId, (state) => settlePress(state, went, null));
    else if (isBack) void askOfPress(tabId, went);
  }
  const { unsure } = readDraft(tabId);
  const found = unsure ? foundIn(tabId, unsure) : null;
  if (found) leaveBox(tabId, found);
  else if (isBack && unsure) void askOfBox(tabId, unsure);
  else if (isBack) settleBox(tabId, null);
}

/** How a message goes that may have gone before. */
export interface Again {
  /** Its own from before, when it is the same message still. */
  key?: string;
  /** How it went before, while nobody knows whether that arrived. */
  before?: Went;
}

/** Sent once more under its key, it may have gone either time. */
export function eitherOf(before: Went | undefined, went: Went): Went {
  if (!before) return went;
  return { ...went, at: before.at, epoch: before.epoch === went.epoch ? went.epoch : null };
}

/**
 * The box is sent, taken out as `draft`. A message in it that may have gone before is asked after
 * first: one the daemon has does not go twice, and with something added to it, nothing goes until
 * the person knows. What there is to hand over still, or what became of it.
 */
export async function askBeforeSending(
  tabId: string,
  draft: ComposerDraft,
): Promise<(Again & { draft: ComposerDraft }) | 'sent' | 'queued' | 'kept'> {
  const { unsure, ...fresh } = draft;
  if (!unsure) return { draft };
  const same = unsureSendOf(draft);
  const fate = unsure.isMissing ? 'missing' : await fateOf(tabId, unsure);
  if (fate === 'pending' || (isFound(fate) && !same)) {
    putBack(tabId, draft);
    if (fate === 'pending') changeDaemonChat(tabId, noteUnsure);
    else leaveBox(tabId, fate);
    return 'kept';
  }
  settleBox(tabId, null);
  if (isFound(fate)) return fate;
  // Under the key of one that was withdrawn the daemon would say it went.
  if (fate === 'withdrawn') return { draft: fresh };
  const marked = fate === 'missing' ? { ...draft, unsure: { ...unsure, isMissing: true } } : draft;
  if (!same) return { draft: marked };
  return { draft: marked, key: same.key, ...(fate === 'unknown' ? { before: same } : {}) };
}

/** The same of a button that sends `sent`: true once the daemon has it, false while it is unsure. */
export async function askBeforePress(tabId: string, sent: string): Promise<Again | boolean> {
  const before = pressesOf(daemonChatOf(tabId)).find((press) => press.sent === sent);
  if (!before) return {};
  // It is this press's from here on: the conversation opened again meanwhile says nothing of it.
  changeDaemonChat(tabId, (state) => settlePress(state, before, null));
  const fate = await fateOf(tabId, before);
  if (fate === 'pending') {
    changeDaemonChat(tabId, (state) => notePress(state, before));
    return false;
  }
  if (isFound(fate)) return true;
  if (fate === 'withdrawn') return {};
  return { key: before.key, ...(fate === 'unknown' ? { before } : {}) };
}
