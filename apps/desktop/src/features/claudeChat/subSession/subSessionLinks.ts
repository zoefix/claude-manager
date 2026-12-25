// What follows sub-sessions as they live: the link to the parent kept by the CLI's session ids
// once both are known, a tab nested again when its session was linked before (taken up from
// history after a launch), and the title of one put back nested after its page loaded again.
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { conversationTitle } from './subSessionActions';
import {
  keepLink,
  moveLink,
  nameSubSession,
  takeLeftLink,
  useSubSessionStore,
} from './subSessionStore';

const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState().chats;

const seenSessions = new Map<string, string | null>();
let isFollowing = false;

/**
 * The id Claude knows a sub-session by, when its tab moved to another session since: the one kept
 * for the session it was in before (`/clear`), else the one it was started under.
 */
function carriedId(child: TerminalTab, session: string, previous: string | null): string | null {
  const { links } = useSubSessionStore.getState();
  if (links[session]) return null;
  const before = previous ? links[previous] : undefined;
  if (previous && previous !== session && before) return before.id ?? previous;
  return child.newSession && child.newSession !== session ? child.newSession : null;
}

/** The title kept with `session`'s link, for a tab that has none (its page loaded again). */
function nameFromLink(tabId: string, session: string): void {
  const { links, titles } = useSubSessionStore.getState();
  const title = links[session]?.title;
  // A link kept after the title was lost holds the folder's name, which would hide a better title.
  if (title === terminal().tabs[tabId]?.title) return;
  if (!titles[tabId] && title) nameSubSession(tabId, title);
}

function link(child: TerminalTab, parent: string, previous: string | null = null): void {
  const childSession = chats()[child.id]?.sessionId;
  const parentSession = chats()[parent]?.sessionId;
  if (!childSession) return;
  // Before the link is kept again, which would otherwise keep where it works as its title.
  nameFromLink(child.id, childSession);
  if (!parentSession) return;
  const id = carriedId(child, childSession, previous);
  keepLink(childSession, {
    parent: parentSession,
    title: conversationTitle(child.id),
    at: Date.now(),
    ...(id ? { id } : {}),
  });
}

/** A tab now names a session: kept as a link, or nested again by one kept before. */
function relink(tabId: string, session: string, previous: string | null): void {
  const { tabs, order } = terminal();
  const tab = tabs[tabId];
  if (!tab) return;
  takeLeftLink(tabId, session);
  // Its agent named it: what it went by until then is an id nobody was given.
  if (tab.standIn && tab.standIn !== session) moveLink(tab.standIn, session);
  const slotTabs = (order[tab.slot] ?? []).flatMap((id) => tabs[id] ?? []);
  const { links, titles } = useSubSessionStore.getState();
  if (tab.parent) link(tab, tab.parent, previous);
  for (const child of slotTabs) if (child.parent === tabId) link(child, tabId);
  const known = links[session];
  if (!tab.parent && known) {
    const parent = slotTabs.find((other) => chats()[other.id]?.sessionId === known.parent);
    if (parent) {
      terminal().setParent(tabId, parent.id);
      if (!titles[tabId] && known.title) nameSubSession(tabId, known.title);
    }
  }
  for (const other of slotTabs) {
    const otherSession = chats()[other.id]?.sessionId;
    if (other.parent || !otherSession || links[otherSession]?.parent !== session) continue;
    terminal().setParent(other.id, tabId);
    const title = links[otherSession]?.title;
    if (!titles[other.id] && title) nameSubSession(other.id, title);
  }
}

/** Watches which session each tab holds, from now on. */
export function followSubSessions(): void {
  if (isFollowing) return;
  isFollowing = true;
  useChatStore.subscribe((state) => {
    for (const [tabId, chat] of Object.entries(state.chats)) {
      const session = chat.sessionId;
      const previous = seenSessions.get(tabId) ?? null;
      if (previous === session) continue;
      seenSessions.set(tabId, session);
      if (session) relink(tabId, session, previous);
    }
    for (const tabId of seenSessions.keys()) if (!state.chats[tabId]) seenSessions.delete(tabId);
  });
}
