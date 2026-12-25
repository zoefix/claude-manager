// Closing a tab whose session is in a managed worktree. The CLI asks "keep or remove" when it
// exits by itself, and nothing lets this app answer that, so the app applies the CLI's documented
// rule with git: a clean worktree goes with the tab, one that holds work is asked about. Where git
// takes a while, as on a slow shared folder, the question comes at once and can be answered while
// git still counts.
import { create } from 'zustand';
import { goesOnInTerminal } from '@/features/terminal/besideChat';
import { goesBackTo } from '@/features/terminal/hostEnd';
import { closeTabs } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ask, detach } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { hasWork, type RemoveReason } from './worktreeModel';
import { askWorktree, CLOSE_CHECK_TIMEOUT_MS, REMOVAL_TIMEOUT_MS } from './worktreeRequests';

export interface CloseAsk {
  tabId: string;
  name: string;
  branch: string | null;
  changes: number | null;
  ahead: number | null;
  /** Git is still counting what the worktree holds. */
  isChecking: boolean;
}

export interface CloseOutcome {
  kind: 'removed' | 'kept' | 'failed';
  name: string;
  reason: RemoveReason;
}

interface QueuedAsk extends CloseAsk {
  slot: number;
  path: string;
  /** When the person asked to close: questions keep that order, however long git takes. */
  order: number;
}

const MAX_WAITING_OUTCOMES = 20;
/** A check that takes longer than this shows its question while git still counts. */
export const CLOSE_ASK_DELAY_MS = 600;

/** Questions waiting for the person, oldest first. Each account shows its own, one at a time. */
const useCloseStore = create<{ asks: readonly QueuedAsk[] }>()(() => ({ asks: [] }));
/** Tabs whose worktree is being looked at, or whose question is waiting: the close that asked. */
const closing = new Map<string, number>();
/** Of those, the ones git is still looking at: the look settles what becomes of the tab. */
const looking = new Map<string, number>();
let nextClose = 1;
const listeners = new Set<(outcome: CloseOutcome) => void>();
const waitingOutcomes: CloseOutcome[] = [];

function emit(outcome: CloseOutcome): void {
  if (listeners.size === 0) {
    waitingOutcomes.push(outcome);
    if (waitingOutcomes.length > MAX_WAITING_OUTCOMES) waitingOutcomes.shift();
    return;
  }
  for (const listener of [...listeners]) listener(outcome);
}

/** Hears how each removal or keeping ended. What ended while nobody listened is told first. */
export function onCloseOutcome(listener: (outcome: CloseOutcome) => void): () => void {
  listeners.add(listener);
  for (const outcome of waitingOutcomes.splice(0)) listener(outcome);
  return () => {
    listeners.delete(listener);
  };
}

/** Closes the tab. The screen does not go to one whose own close is under way. */
function closeTab(tabId: string): void {
  closeTabs([tabId], [...closing.keys()]);
}

/** Closes the tab, then removes the worktree through the tab's bridge, which outlives it for that. */
async function closeAndRemove(
  tabId: string,
  worktree: { path: string; name: string },
  force: boolean,
): Promise<void> {
  const { name } = worktree;
  const bridge = detach(tabId);
  closeTab(tabId);
  if (!bridge) {
    emit({ kind: 'failed', name, reason: 'failed' });
    return;
  }
  // The bridge waits for the tab's `claude` to be gone before it lets git remove anything.
  const answer = await askWorktree(
    bridge,
    { type: 'worktree_remove', path: worktree.path, force, wait: true },
    REMOVAL_TIMEOUT_MS,
  );
  bridge.close();
  emit(
    answer?.ok
      ? { kind: 'removed', name, reason: answer.reason }
      : { kind: 'failed', name, reason: answer?.reason || 'failed' },
  );
}

/**
 * Closes the tab and keeps its worktree. The bridge outlives the tab to take off the lock its
 * `claude` leaves on the worktree when hung up, which would otherwise keep it in use for good.
 */
async function closeAndKeep(
  tabId: string,
  worktree: { path: string; name: string },
): Promise<void> {
  const bridge = detach(tabId);
  closeTab(tabId);
  emit({ kind: 'kept', name: worktree.name, reason: '' });
  if (!bridge) return;
  await askWorktree(
    bridge,
    { type: 'worktree_release', path: worktree.path, wait: true },
    REMOVAL_TIMEOUT_MS,
  );
  bridge.close();
}

function needsNoQuestion(tabId: string): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  const chat = useChatStore.getState().chats[tabId];
  if (tab?.phase !== 'ready' || chat?.phase !== 'active') return true;
  // One the phone started, or a plugin opened, goes on there without the tab, in its worktree; so
  // does one a terminal has.
  return (
    chat.worktree?.isManaged !== true ||
    goesBackTo(tabId) !== null ||
    (chat.sessionId !== null && goesOnInTerminal(tab.slot, chat.sessionId))
  );
}

/** Shows the tab's question, or puts what is now known in the one already shown. */
function putAsk(ask: QueuedAsk): void {
  useCloseStore.setState((state) => {
    const others = state.asks.filter((queued) => queued.tabId !== ask.tabId);
    return { asks: [...others, ask].sort((a, b) => a.order - b.order) };
  });
}

function withdrawAsk(tabId: string): void {
  useCloseStore.setState((state) => ({
    asks: state.asks.filter((queued) => queued.tabId !== tabId),
  }));
}

/** Done with the tab's close: its question, shown or not, goes. */
function endClose(tabId: string): void {
  closing.delete(tabId);
  withdrawAsk(tabId);
}

async function closeWithCare(tabId: string): Promise<void> {
  if (!useTerminalStore.getState().tabs[tabId] || closing.has(tabId)) return;
  const session = useChatStore.getState().chats[tabId]?.worktree;
  if (needsNoQuestion(tabId) || !session) {
    closeTab(tabId);
    return;
  }
  const order = nextClose++;
  closing.set(tabId, order);
  const isCurrent = () => closing.get(tabId) === order;
  const askAbout = (
    worktree: Pick<QueuedAsk, 'path' | 'name' | 'branch'>,
    work: Pick<QueuedAsk, 'changes' | 'ahead' | 'isChecking'>,
  ) => {
    const slot = useTerminalStore.getState().tabs[tabId]?.slot;
    if (slot === undefined) return;
    const { path, name, branch } = worktree;
    putAsk({ tabId, slot, order, path, name, branch, ...work });
  };
  const early = window.setTimeout(() => {
    if (isCurrent() && !needsNoQuestion(tabId)) {
      askAbout(session, { changes: null, ahead: null, isChecking: true });
    }
  }, CLOSE_ASK_DELAY_MS);
  looking.set(tabId, order);
  const answer = await ask(
    tabId,
    { type: 'worktree_status', path: session.path, detail: true },
    CLOSE_CHECK_TIMEOUT_MS,
  );
  if (looking.get(tabId) === order) looking.delete(tabId);
  window.clearTimeout(early);
  // The person answered while git counted: that settled it.
  if (!isCurrent()) return;
  // Closed some other way while the bridge looked.
  if (!useTerminalStore.getState().tabs[tabId]) {
    endClose(tabId);
    return;
  }
  const found = answer?.worktree ?? null;
  const isGone = answer !== null && found?.isManaged !== true;
  // A session that ended meanwhile leaves nothing to ask: the worktree stays.
  if (isGone || needsNoQuestion(tabId)) {
    endClose(tabId);
    closeTab(tabId);
    return;
  }
  if (found && hasWork(found) === false) {
    endClose(tabId);
    void closeAndRemove(tabId, found, false);
    return;
  }
  askAbout(found ?? session, {
    changes: found?.changes ?? null,
    ahead: found?.ahead ?? null,
    isChecking: false,
  });
}

/**
 * Closes a tab the way the person asked to. A tab whose session is in a managed worktree first
 * finds out what the worktree holds: nothing, and it goes with the tab; work, and the person is
 * asked, with the tab still open.
 */
export function requestCloseTab(id: string): void {
  void closeWithCare(id);
}

/**
 * Closes several tabs, each the way `requestCloseTab` closes one: those with nothing to ask
 * together, so the screen moves once, to a tab that stays; the ones that must ask queue up in
 * this order.
 */
export function requestCloseTabs(ids: readonly string[]): void {
  const atOnce = new Set(ids.filter((id) => !closing.has(id) && needsNoQuestion(id)));
  closeTabs([...atOnce], [...ids, ...closing.keys()]);
  for (const id of ids) if (!atOnce.has(id)) void closeWithCare(id);
}

/** The question this account's window should be asking now; null when there is none. */
export function useCloseAsk(slot: number): CloseAsk | null {
  return useCloseStore((state) => state.asks.find((ask) => ask.slot === slot) ?? null);
}

function takeAsk(tabId: string): QueuedAsk | null {
  const ask = useCloseStore.getState().asks.find((queued) => queued.tabId === tabId) ?? null;
  endClose(tabId);
  return ask;
}

/** The person's answer: keep the worktree and close, remove it and close, or leave the tab open. */
export function answerClose(tabId: string, answer: 'keep' | 'remove' | 'cancel'): void {
  const ask = takeAsk(tabId);
  if (!ask || answer === 'cancel') return;
  void (answer === 'keep' ? closeAndKeep(tabId, ask) : closeAndRemove(tabId, ask, true));
}

/**
 * The tab's session ended or the tab is gone: there is nothing left to ask about. A look still
 * under way then closes the tab without a question, as the person asked.
 */
export function forgetCloseAsk(tabId: string): void {
  const isLooking = looking.has(tabId) && looking.get(tabId) === closing.get(tabId);
  if (isLooking) withdrawAsk(tabId);
  else takeAsk(tabId);
}
