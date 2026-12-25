// The conversations the person closed in this window: the last of them can be taken up again, then
// the one before it, and so on. Kept while the app runs.
import { create } from 'zustand';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { ownSession } from '@/features/claudeChat/ownSession';
import { saidProvider } from '@/features/claudeChat/provider';
import { isRecordGone } from '@/features/claudeChat/recovery/goneRecords';
import { isStandIn } from '@/features/claudeChat/viewer/daemonLink';
import type { ErrorCode, Provider } from '@/ipc/types';
import { lastUsed } from './tabRecency';
import { type TerminalTab, useTerminalStore } from './terminalStore';

export interface ClosedConversation {
  session: string;
  /** The project folder its tab was in. */
  cwd: string;
  /** Whose agent it is with; left out it is Claude. */
  provider?: Provider;
  /** The person was told that the conversations in there open in the account's Linux alone. */
  isToldLinuxOnly?: true;
}

/** For each account; the oldest go first. */
const MAX_CLOSED = 50;

/** What a tab fails with when its folder cannot be reached. */
const FOLDER_AWAY: readonly ErrorCode[] = [
  'folder_not_shared',
  'folder_missing',
  'folder_changed',
  'folder_access_denied',
  'folder_unresponsive',
  'not_a_directory',
];

/** By account slot, the next to come back at the end. */
export const useClosedConversations = create<Record<number, readonly ClosedConversation[]>>()(
  () => ({}),
);

/** What the tab's conversation is taken up by; null for a shell, and where nothing was said. */
export function sessionToReopen(tab: TerminalTab): string | null {
  if (tab.kind !== 'claude' || !tab.chat || isRecordGone(tab)) return null;
  const chat = useChatStore.getState().chats[tab.id];
  const own = chat ? ownSession(chat, tab) : null;
  if (own) return isStandIn(tab.id, own) ? null : own;
  const resumed = tab.fork ? null : (tab.resume ?? null);
  // Cleared since, it is on a new conversation, in which nothing was said.
  return chat?.sessionId && chat.sessionId !== resumed ? null : resumed;
}

const without = (closed: readonly ClosedConversation[] | undefined, session: string) =>
  (closed ?? []).filter((one) => one.session !== session);

const isFolderAway = ({ phase, error }: TerminalTab) =>
  phase === 'failed' && error !== null && FOLDER_AWAY.includes(error.code);

/**
 * The person closes these tabs, which are still there. Of several closed at once, the one looked
 * at last comes back first. One that could not reach its folder would only fail again: the others
 * come before it.
 */
export function noteClosed(ids: readonly string[]): void {
  const { tabs } = useTerminalStore.getState();
  const going = ids.flatMap((id) => tabs[id] ?? []).sort((a, b) => lastUsed(a) - lastUsed(b));
  for (const tab of going) {
    const session = sessionToReopen(tab);
    if (!session) continue;
    const one = { session, cwd: tab.cwd, ...saidProvider(tab.provider) };
    useClosedConversations.setState((state) => {
      const others = without(state[tab.slot], session);
      const closed = isFolderAway(tab) ? [one, ...others] : [...others, one];
      return { [tab.slot]: closed.slice(-MAX_CLOSED) };
    });
  }
}

/** The person was told that the conversations in `cwd` open in the account's Linux alone. */
export function noteToldLinuxOnly(slot: number, cwd: string): void {
  useClosedConversations.setState((state) => ({
    [slot]: (state[slot] ?? []).map((one) =>
      one.cwd === cwd ? { ...one, isToldLinuxOnly: true as const } : one,
    ),
  }));
}

/** A tab has the conversation again, or it was deleted: there is nothing to go back to. */
export function forgetClosed(session: string): void {
  for (const [slot, closed] of Object.entries(useClosedConversations.getState())) {
    const left = without(closed, session);
    if (left.length < closed.length) useClosedConversations.setState({ [slot]: left });
  }
}

// Taken up again whichever way, in a copy of its own too, it is not a closed one any more.
useTerminalStore.subscribe((state, previous) => {
  if (state.tabs === previous.tabs) return;
  for (const tab of Object.values(state.tabs)) {
    if (tab.resume && previous.tabs[tab.id]?.resume !== tab.resume) forgetClosed(tab.resume);
  }
});

/** By account slot, every conversation its list has had. */
const listed = new Map<number, Set<string>>();

/** The account's list has these: one it lacks later was deleted, wherever that was done. */
export function noteListed(slot: number, sessions: Iterable<string>): void {
  listed.set(slot, new Set([...(listed.get(slot) ?? []), ...sessions]));
}

export const wasListed = (slot: number, session: string) => listed.get(slot)?.has(session) === true;

/** The account was deleted, or, for tests, as when the app opens. */
export function forgetAllClosed(slot?: number): void {
  if (slot === undefined) {
    useClosedConversations.setState({}, true);
    listed.clear();
  } else {
    useClosedConversations.setState({ [slot]: [] });
    listed.delete(slot);
  }
}
