// A sub-session the background service started for a conversation a tab here shows: its tab opens
// nested under that conversation, out of sight, on the session the card names, and takes up the
// host the service runs it in as any tab opened on a running conversation does (`chatStart.ts`),
// whoever pressed Start, here or on a phone, and whether or not the app was running then. Each
// start is looked at once in this window: one whose tab the person closed had its host ended with
// it, and stays closed.
import { tabOfHost } from '@/features/terminal/chatHosts';
import { readHostRecord } from '@/features/terminal/hostRecord';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost } from '@/ipc/types';
import { saidProvider } from '../provider';
import { runsConversation } from '../viewer/daemonJoin';
import { type DaemonLink, linkOf } from '../viewer/daemonLink';
import { daemonChatOf } from '../viewer/daemonStore';
import { sessionTabOf } from './subSessionIds';
import { isSessionId } from './subSessionModel';
import { nameSubSession, noteAdopting } from './subSessionStore';

/** A host the list did not show yet is looked for once more, this much later. */
const RETRY_MS = 2000;

interface Started {
  session: string;
  title: string;
}

/** Sessions this window looked at, opened or not. */
const seen = new Set<string>();

/** The sub-sessions the tab's conversation says started that this window has not looked at. */
function startedIn(tabId: string): Started[] {
  const found: Started[] = [];
  for (const entry of daemonChatOf(tabId)?.viewer.entries ?? []) {
    const { body } = entry.item;
    if (body.kind !== 'card' || body.ask.kind !== 'subSession') continue;
    if (body.state.state !== 'answered') continue;
    const { session, title } = body.ask;
    if (isSessionId(session) && !seen.has(session)) found.push({ session, title });
  }
  return found;
}

/** Whether no tab holds the host: none of this window's, and none another window wrote into it. */
function isUnheld(host: ChatHost): boolean {
  return tabOfHost(host.id) === null && readHostRecord(host.record) === null;
}

async function hostsOf(link: DaemonLink): Promise<ChatHost[]> {
  try {
    return await link.client.call('chatHost.list', { instance: link.instance });
  } catch {
    return [];
  }
}

function open(tabId: string, start: Started, host: ChatHost): void {
  const terminal = useTerminalStore.getState();
  const parent = terminal.tabs[tabId];
  if (!parent || sessionTabOf(parent.slot, start.session) !== null) return;
  const child = terminal.openTab(parent.slot, 'claude', host.cwd, {
    chat: true,
    parent: tabId,
    isBackground: true,
    resume: start.session,
    ...saidProvider(host.provider),
  });
  nameSubSession(child, start.title);
}

async function adopt(
  tabId: string,
  link: DaemonLink,
  starts: readonly Started[],
  mayRetry: boolean,
): Promise<void> {
  const hosts = await hostsOf(link);
  const missed: Started[] = [];
  for (const start of starts) {
    const host = hosts.find((each) => runsConversation(each, start.session));
    if (!host && mayRetry) {
      missed.push(start);
      continue;
    }
    if (host && isUnheld(host)) open(tabId, start, host);
    noteAdopting(start.session, false);
  }
  if (missed.length > 0) {
    setTimeout(() => void adopt(tabId, link, missed, false), RETRY_MS);
  }
}

/** The tab's conversation changed: a sub-session it started with no tab yet gets one. */
export function followStarts(tabId: string): void {
  const link = linkOf(tabId);
  const parent = useTerminalStore.getState().tabs[tabId];
  if (!link || !parent) return;
  const starts = startedIn(tabId);
  for (const { session } of starts) seen.add(session);
  const untabbed = starts.filter(({ session }) => sessionTabOf(parent.slot, session) === null);
  if (untabbed.length === 0) return;
  for (const { session } of untabbed) noteAdopting(session, true);
  void adopt(tabId, link, untabbed, true);
}

/** Forgets what this window looked at, as a new launch of the app would. Only tests use it. */
export function forgetStarts(): void {
  seen.clear();
}
