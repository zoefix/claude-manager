// What of the app is on screen, as `deskNotice.setSight` tells it: nothing in sight gets a card in
// the notice window.
import type { ChatState } from '@/features/claudeChat/chatModel';
import { isSameChat } from '@/features/claudeChat/viewer/decode';
import { leadChatKey, taskChatKey } from '@/features/crew/chat/watchedChat';
import { parseCrewSearch } from '@/features/crew/crewSearch';
import { sessionOf } from '@/features/terminal/conversationLabels';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { ChatRef, InstanceView, SetDeskSight } from '@/ipc/types';

/** As many conversations as the daemon takes of one window. */
const MAX_CHATS = 16;

export interface OnScreen {
  chats: readonly ChatRef[];
  project?: string;
  goal?: string;
}

/** What the window keeps, as far as a page shows it. */
export interface Kept {
  order: Readonly<Record<number, readonly string[]>>;
  active: Readonly<Record<number, string | null>>;
  tabs: Readonly<
    Record<string, Pick<TerminalTab, 'id' | 'kind' | 'resume' | 'fork' | 'continues'>>
  >;
  chats: Readonly<Record<string, Pick<ChatState, 'sessionId'>>>;
  /** The conversations watched, by tab or by 協作's keys, which last as long as their views. */
  viewers: Readonly<Record<string, { viewer: { chat: ChatRef } }>>;
  accounts: readonly { instance: Pick<InstanceView['instance'], 'id' | 'slot'> }[];
  /** The project of 協作's page while that shows. */
  project: string | null;
}

/** The conversation of the tab an account's page shows, chosen as `TerminalArea` does. */
function tabChat(slot: number, kept: Kept): ChatRef | null {
  const tabs = (kept.order[slot] ?? []).flatMap((id) => kept.tabs[id] ?? []);
  const tab = tabs.find(({ id }) => id === kept.active[slot]) ?? tabs[0];
  // A conversation that goes on in a terminal is as much in sight there.
  const beside = tab?.continues?.session;
  if (!tab || (tab.kind !== 'claude' && !beside)) return null;
  const watched = kept.viewers[tab.id];
  if (watched) return watched.viewer.chat;
  const account = kept.accounts.find(({ instance }) => instance.slot === slot);
  const session = beside ?? sessionOf(tab, kept.chats[tab.id]);
  return account && session ? { instance: account.instance.id, session } : null;
}

/**
 * The goal 協作 shows: the one its address names, else the one whose conversation is on screen. A
 * goal that leaves stays there for a moment beside the next.
 */
function shownGoal(search: object, open: readonly string[]): string | undefined {
  const { tab, goal } = parseCrewSearch(search);
  if (tab !== 'chat' || goal === 'new') return undefined;
  return goal && (open.length === 0 || open.includes(goal)) ? goal : open.at(-1);
}

/** 協作's page on `project`, with the conversations it shows: 駕駛員's, and one on a task. */
function crewOnScreen(project: string, search: object, viewers: Kept['viewers']): OnScreen {
  const lead = leadChatKey('');
  const task = taskChatKey('');
  const chats: ChatRef[] = [];
  const goals: string[] = [];
  for (const [key, { viewer }] of Object.entries(viewers)) {
    if (!key.startsWith(lead) && !key.startsWith(task)) continue;
    chats.push(viewer.chat);
    if (key.startsWith(lead)) goals.push(key.slice(lead.length));
  }
  const goal = shownGoal(search, goals);
  return { chats, project, ...(goal ? { goal } : {}) };
}

/** What the page at `pathname` shows. */
export function onScreen(page: { pathname: string; search: object }, kept: Kept): OnScreen {
  if (kept.project !== null) return crewOnScreen(kept.project, page.search, kept.viewers);
  const slot = /^\/accounts\/(\d+)\/?$/.exec(page.pathname)?.[1];
  const chat = slot === undefined ? null : tabChat(Number(slot), kept);
  return { chats: chat ? [chat] : [] };
}

/**
 * What `window` tells the daemon: its label alone while it is not the one in front. In front it
 * tells by itself of what a toast says, whatever page it shows.
 */
export function sightOf(window: string, shown: OnScreen | null): SetDeskSight {
  if (!shown) return { window };
  const chats = shown.chats
    .filter((chat, at, all) => all.findIndex((each) => isSameChat(each, chat)) === at)
    .slice(0, MAX_CHATS)
    .map(({ instance, session }) => ({ instance, session }));
  return {
    window,
    isFront: true,
    ...(chats.length > 0 ? { chats } : {}),
    ...(shown.project ? { project: shown.project } : {}),
    ...(shown.goal ? { goal: shown.goal } : {}),
  };
}
