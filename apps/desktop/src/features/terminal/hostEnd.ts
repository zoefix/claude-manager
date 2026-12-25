import { useChatStore } from '@/features/claudeChat/chatStore';
import { isTakenOver } from '@/features/claudeChat/pluginChat';
import { detachedPortSettled } from '@/features/claudeChat/viewer/daemonAsk';
import type { ChatHost, ChatRecord, ChatRef, PluginActor } from '@/ipc/types';
import {
  chatHostOf,
  endHost as end,
  type HostClient,
  isHostOver,
  releaseChatHost,
  tabOfHost,
} from './chatHosts';
import { forgetHostRecord, hostRecordOf, patchHostRecord, readHostRecord } from './hostRecord';
import { isConversationRunning } from './hostRuns';
import { handOnLeftHosts, leaveHost } from './leftHosts';
import { giveBackToPhone } from './phoneHandBack';
import { giveBackToPlugin } from './pluginHandBack';
import { currentTabRecord } from './tabRecord';

/** Says in the record that the tab was closed, so a relaunch meanwhile never brings it back. */
function markClosing(client: HostClient, host: ChatHost): void {
  const record = readHostRecord(host.record);
  if (!record) return;
  const closing = { ...record, tab: { ...record.tab, isClosing: true as const } };
  void client
    .call('chatHost.update', {
      host: host.id,
      record: closing as unknown as ChatRecord,
      revision: host.revision,
    })
    .catch(() => {});
}

/** The host of a closed tab is this tab's now: a relaunch puts it back as this one. */
function unmarkClosing(tabId: string): void {
  const tab = currentTabRecord(tabId);
  if (tab) void patchHostRecord(tabId, 'tab', tab, { immediate: true });
}

/** Ends a closed tab's host, unless its conversation went on there in a tab, which keeps it. */
async function endUnlessHeld(client: HostClient, host: string): Promise<void> {
  const holder = tabOfHost(host);
  if (holder === null) await end(client, host);
  else unmarkClosing(holder);
}

/** By session: what closed tabs had, while their worktree is removed or let go. */
const closing = new Map<string, Promise<void>>();

/**
 * Settles once a closed tab is through with the conversation `session`; null when none is still at
 * it. Until then its `claude` is on its way out and its worktree may be going: a tab that joined it
 * would end with it, and one that started it again would stand in a folder being removed.
 */
export function closingOf(session: string): Promise<void> | null {
  return closing.get(session.toLowerCase()) ?? null;
}

function noteClosing(session: string, ended: Promise<void>): void {
  const key = session.toLowerCase();
  closing.set(key, ended);
  void ended.then(() => {
    if (closing.get(key) === ended) closing.delete(key);
  });
}

/**
 * The sessions `/clear` went on from in `chat`, whose folder is the same worktree. A host names
 * only the latest: the background service knows them all, however often the app was opened since.
 */
async function clearedBefore(client: HostClient, chat: ChatRef): Promise<readonly string[]> {
  try {
    const { live } = await client.call('chat.list', { instance: chat.instance, limit: 1 });
    return live.find((entry) => entry.chat.session === chat.session)?.previous ?? [];
  } catch {
    return [];
  }
}

/** Has whoever opens `chat`, or one it went on from, wait for `ended`. */
async function noteAllClosing(
  client: HostClient,
  chat: ChatRef,
  ended: Promise<void>,
): Promise<void> {
  noteClosing(chat.session, ended);
  for (const session of await clearedBefore(client, chat)) noteClosing(session, ended);
}

/**
 * Whose the tab's conversation is again once the tab closes, still running: the phone's that
 * started it, or the plugin's that opened it. Null for one that ends with its tab.
 */
export function goesBackTo(tabId: string): 'phone' | PluginActor | null {
  const host = chatHostOf(tabId);
  if (host?.engine !== 'daemon' || !isConversationRunning(host)) return null;
  const record = hostRecordOf(tabId);
  if (record?.origin === 'phone') return 'phone';
  // Once the person sent something in it, the conversation is theirs: it ends with the tab.
  const isPersons = isTakenOver(useChatStore.getState().chats[tabId]?.items ?? []);
  return isPersons ? null : (record?.plugin ?? null);
}

/**
 * Ends a closed chat tab's host: its programs, its record and its pictures. A conversation the
 * phone started or a plugin opened, which the tab took up, goes back to them instead, still
 * running, unless the person ends it there and then.
 */
export function endChatHost(tabId: string): void {
  const taker = goesBackTo(tabId);
  const chat = useChatStore.getState().chats[tabId];
  const title = chat?.cliTitle?.title ?? chat?.title ?? null;
  const held = releaseChatHost(tabId);
  forgetHostRecord(tabId);
  if (!held) return;
  const { host, client } = held;
  if (taker === 'phone') {
    giveBackToPhone(client, host, title, () => end(client, host.id));
    return;
  }
  if (taker) {
    giveBackToPlugin(client, host, taker, title, () => end(client, host.id));
    return;
  }
  // A worktree is being removed through the conversation: its host goes once that is done.
  const removal = detachedPortSettled(tabId);
  if (!removal) {
    void end(client, host.id);
    return;
  }
  markClosing(client, host);
  const ended = removal.then(() => endUnlessHeld(client, host.id));
  if (host.chat) void noteAllClosing(client, host.chat, ended);
}

/**
 * A tab about to close whose conversation goes on in tab `next`: its host, whose `claude` ended,
 * stays until that one took up what the background service kept there, and for good when it goes on
 * in that very host. One that still runs ends with its tab.
 */
export function handOnChatHost(tabId: string, next: string): void {
  handOnLeftHosts(tabId, next);
  const going = chatHostOf(tabId);
  if (!going || !isHostOver(going)) return;
  const held = releaseChatHost(tabId);
  if (!held) return;
  const { host, client } = held;
  markClosing(client, host);
  void leaveHost(next, host).then(() => endUnlessHeld(client, host.id));
}
