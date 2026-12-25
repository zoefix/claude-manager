// What the rest of the chat keeps following on a tab on the daemon's engine, as it follows the
// app's own bridge: each message and each turn's end, the session's title and own id, the
// folder's past sessions, the worktree the session's directory is in. Only what events added
// counts; a snapshot is the past, already followed or never seen live.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatDesktop } from '@/ipc/types';
import type { ChatPane } from '../chatModel';
import { useChatStore } from '../chatStore';
import { refreshSessions } from '../history/historyActions';
import { holdOwnSession } from '../ownSession';
import { rememberSessionEffort } from '../prefs/sessionEffort';
import type { RewindPoint } from '../rewind/rewindActions';
import { askSessionTitle } from '../sessionTitle';
import { isFinished } from '../tasks/taskModel';
import { isRecord } from '../wireValues';
import { noteLaunchTookMessage } from '../worktree/worktreeLaunch';
import { followHello, followSession } from '../worktree/worktreeSession';
import { linkOf } from './daemonLink';
import { withView } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { holdOnceNamed } from './providerStart';
import {
  activateView,
  leaveViewStart,
  revealViewTasks,
  setViewRewind,
  showViewPane,
} from './viewState';

export type AddedItem = { kind: 'user'; text: string } | { kind: 'turnEnd' };

/**
 * The items the events from `before` up to `upTo` added, in order: what is followed live. Events
 * past a gap are left for the watch that fills it.
 */
export function itemsAddedIn(source: unknown, before: number, upTo: number): AddedItem[] {
  const events = isRecord(source) && Array.isArray(source.events) ? source.events : [];
  const added: AddedItem[] = [];
  for (const event of events) {
    if (!isRecord(event) || typeof event.seq !== 'number') continue;
    if (event.seq < before || event.seq >= upTo) continue;
    const body = isRecord(event.body) ? event.body : null;
    if (body?.kind !== 'itemAdded' || !isRecord(body.item) || !isRecord(body.item.body)) continue;
    const item = body.item.body;
    if (item.kind === 'user' && typeof item.text === 'string') {
      added.push({ kind: 'user', text: item.text });
    } else if (item.kind === 'turnEnd') {
      added.push({ kind: 'turnEnd' });
    }
  }
  return added;
}

export function followAdded(tabId: string, added: readonly AddedItem[]): void {
  for (const item of added) {
    if (item.kind === 'user') {
      // Whatever sent it, the daemon typed it into the terminal's box.
      const event = { kind: 'user' as const, text: item.text, origin: 'composer', images: 0 };
      holdOwnSession(tabId);
      noteLaunchTookMessage(tabId);
      // The conversation moved on: going back to before a prompt is no longer on offer.
      useChatStore.getState().setPendingRewind(tabId, null);
      followSession(tabId, event);
    } else {
      // Taken up again later, the session starts at the effort it ran at.
      const chat = useChatStore.getState().chats[tabId];
      if (chat) rememberSessionEffort(chat.sessionId, chat.effort);
      // Claude Code names a session after its first turns.
      askSessionTitle(tabId);
    }
  }
}

interface Restored {
  pane: ChatPane | null;
  rewind: RewindPoint | null;
}

/** What a tab put back showed, for when its conversation shows again. */
const restored = new Map<string, Restored>();

export function restoreView(tabId: string, view: Restored): void {
  restored.set(tabId, view);
}

/** Links that already asked what a session's view asks once it is up. */
const asked = new WeakSet<object>();

/** A snapshot came: the chat shows, and what the view asks a session is asked. */
export function followOpened(tabId: string): void {
  const state = daemonChatOf(tabId);
  const link = linkOf(tabId);
  if (!state || !link) return;
  if (state.view.phase !== 'active' && state.view.phase !== 'unavailable') {
    const back = restored.get(tabId);
    restored.delete(tabId);
    changeDaemonChat(tabId, (tab) =>
      withView(tab, (view) =>
        setViewRewind(showViewPane(activateView(view), back?.pane ?? 'chat'), back?.rewind ?? null),
      ),
    );
  }
  holdOnceNamed(tabId);
  if (asked.has(link)) return;
  asked.add(link);
  refreshSessions(tabId);
  askSessionTitle(tabId);
  holdOwnSession(tabId);
}

/** How a tab stood on what its terminal asks before the conversation begins (`startPrompt`). */
export interface StartPromptSeen {
  isAsked: boolean;
  /** Its chat was there, for the person to type in. */
  isOpen: boolean;
}

export function startPromptSeen(tabId: string): StartPromptSeen {
  const chat = useChatStore.getState().chats[tabId];
  return { isAsked: Boolean(chat?.startPrompt), isOpen: chat?.phase === 'active' };
}

/**
 * The terminal began to ask something before the conversation begins, or is done asking. A tab
 * that opens on it, or that is not the one in front, shows the terminal meanwhile. Under someone
 * who may be typing in the chat that does not come up by itself, as their next key would answer
 * it: the chat says so, with the way there (`startPrompt/`).
 */
export function followStartPrompt(tabId: string, was: StartPromptSeen): void {
  const { isAsked } = startPromptSeen(tabId);
  if (isAsked === was.isAsked) return;
  if (!isAsked) {
    changeDaemonChat(tabId, (state) => withView(state, leaveViewStart));
    return;
  }
  const { tabs, active } = useTerminalStore.getState();
  const tab = tabs[tabId];
  // One that is no tab's (協作's) shows its terminal in a way of its own.
  if (!tab || (was.isOpen && active[tab.slot] === tabId)) return;
  useChatStore.getState().showPane(tabId, 'terminal');
}

/** What only the desktop shows changed: the session's directory and its worktree base. */
export function followDesktop(tabId: string, was: ChatDesktop | null, now: ChatDesktop): void {
  if (was === null) {
    const base = isRecord(now) ? now.baseRef : undefined;
    followHello(tabId, base === 'fresh' || base === 'head' ? base : null);
  }
  const cwd = isRecord(now) && typeof now.sessionCwd === 'string' ? now.sessionCwd : null;
  const wasCwd = isRecord(was) && typeof was.sessionCwd === 'string' ? was.sessionCwd : null;
  if (cwd !== null && cwd !== wasCwd) followSession(tabId, { kind: 'cwd', cwd });
  // Asked to go on, a subagent runs under the id it had: one cleared from the panel is back in it.
  const back = (useChatStore.getState().chats[tabId]?.tasks ?? [])
    .filter((task) => task.isCleared && !isFinished(task))
    .map((task) => task.id);
  if (back.length === 0) return;
  changeDaemonChat(tabId, (state) => withView(state, (view) => revealViewTasks(view, back)));
}
