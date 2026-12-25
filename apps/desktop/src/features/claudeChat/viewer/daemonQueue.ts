// The waiting list of a tab on the daemon's engine: the daemon's own queue, which an entry leaves by
// `unqueue`, back to the box or not. One taken back leaves the list at once, and comes back if the
// daemon would not let it go.
import { beginsAsPluginWords } from '@/features/plugins/pluginWords';
import { i18n } from '@/i18n';
import { showToast } from '@/ui/Toast';
import type { QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import { MAX_IMAGES } from '../composerFiles';
import { readDraft } from '../draft/draftStore';
import { hasUnsent } from '../queue/sendButton';
import { isHandedOver } from '../queue/tellNow';
import { REPORT_HEAD } from '../subSession/subSessionModel';
import { canRetry, desktopCommand, noteRefusal, stop, tryCommand } from './daemonCommands';
import { putInBox, settleUnheard, unqueue } from './unqueue';
import { whileUnderWay } from './wordsUnderWay';

const store = () => useChatStore.getState();

/** The list takes no more: the message stays with whoever sent it. */
export function sayQueueFull(): void {
  showToast({ title: i18n.t('chat.queue.full'), tone: 'warn' });
}

/**
 * What waits goes without waiting for the turn, or for a compaction: that stops, and its end sends
 * the list. One that did not go in is sent again, where the daemon can: at once, or once a running
 * turn ends.
 */
export function sendNow(tabId: string): void {
  const chat = store().chats[tabId];
  if (!chat) return;
  const [head] = chat.waiting;
  const isAtWork = chat.isRunning || chat.compactingSince !== null;
  if (head && canRetry(tabId) && (hasUnsent(chat.waiting) || !isAtWork)) void retry(tabId);
  else if (isAtWork) stop(tabId);
}

/** Has the agent read what waits at its next step, with nothing stopped for it. */
export async function tellNow(tabId: string): Promise<void> {
  if (await desktopCommand(tabId, 'tell', { kind: 'tellNow' })) return;
  showToast({ title: i18n.t('codex.chat.queue.tellFailed'), tone: 'warn' });
}

async function retry(tabId: string): Promise<void> {
  const outcome = await tryCommand(tabId, 'retry', { kind: 'retry' });
  if ('error' in outcome) noteRefusal(tabId, outcome.error);
}

/** Pictures on their way back to a tab's box, for as long as the daemon does not answer. */
const comingBack = new Map<string, number>();

/** How many pictures the box still takes, beside those it is about to get; words always fit. */
function roomIn(tabId: string): number {
  const held = readDraft(tabId).images.length + (comingBack.get(tabId) ?? 0);
  return Math.max(0, MAX_IMAGES - held);
}

/** Brings entries back to the box, in order, ahead of what is typed there. */
async function bringBack(tabId: string, entries: readonly QueuedPrompt[]): Promise<void> {
  const count = entries.reduce((sum, entry) => sum + entry.images.length, 0);
  comingBack.set(tabId, (comingBack.get(tabId) ?? 0) + count);
  try {
    await putInBox(tabId, await Promise.all(entries.map(({ id }) => unqueue(tabId, id, true))));
    await settleUnheard(tabId);
  } finally {
    const others = (comingBack.get(tabId) ?? count) - count;
    if (others > 0) comingBack.set(tabId, others);
    else comingBack.delete(tabId);
  }
}

/** An entry back in the box, its words ahead of what is typed; false when its pictures do not fit. */
export function takeBack(tabId: string, entryId: string): boolean {
  const entry = store().chats[tabId]?.waiting.find((each) => each.id === entryId);
  if (!entry) return true;
  if (entry.images.length > roomIn(tabId)) return false;
  void whileUnderWay(tabId, bringBack(tabId, [entry]));
  return true;
}

export function discard(tabId: string, entryId: string): void {
  void unqueue(tabId, entryId, false);
}

/** A plugin's words and a sub-session's report never become the person's to send. */
export function isOthersWords(text: string): boolean {
  return beginsAsPluginWords(text) || text.startsWith(REPORT_HEAD);
}

/** The entries the box takes, in order, up to the first whose pictures do not fit. */
function takenByBox(tabId: string): QueuedPrompt[] {
  let room = roomIn(tabId);
  const taken: QueuedPrompt[] = [];
  for (const entry of store().chats[tabId]?.waiting ?? []) {
    if (isOthersWords(entry.text) || isHandedOver(entry)) continue;
    if (entry.images.length > room) break;
    room -= entry.images.length;
    taken.push(entry);
  }
  return taken;
}

/** The whole list back in the box; returns how many entries go. */
export function takeBackAll(tabId: string): number {
  const taken = takenByBox(tabId);
  if (taken.length > 0) void whileUnderWay(tabId, bringBack(tabId, taken));
  return taken.length;
}

/** The whole list back in the box, once it is there. */
export async function bringAllBack(tabId: string): Promise<void> {
  const taken = takenByBox(tabId);
  if (taken.length > 0) await whileUnderWay(tabId, bringBack(tabId, taken));
}
