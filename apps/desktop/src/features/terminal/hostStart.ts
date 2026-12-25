import { saidProvider } from '@/features/claudeChat/provider';
import type { DaemonClient } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import type { ApiError, ChatHost, ChatRecord } from '@/ipc/types';
import { chatHostOf, everyHost, holdChatHost, isHostUsable, releaseChatHost } from './chatHosts';
import { forgetHostRecord, noteRecordSaved, recordForNewHost, recordSeq } from './hostRecord';
import { endLeftHost, leaveHost } from './leftHosts';
import { currentTabRecord } from './tabRecord';
import { useTerminalStore } from './terminalStore';

export interface HostTarget {
  client: Pick<DaemonClient, 'call'>;
  /** The account the tab's programs run in. */
  instance: string;
  appVersion: string;
}

type ReplacedListener = (tabId: string, previous: ChatHost, next: ChatHost) => unknown;

/** Moving a tab's pictures to its new host may take this long before the old one ends. */
const MOVE_TIMEOUT_MS = 10_000;

const preparing = new Map<string, Promise<ChatHost | null>>();
/** Why the last host made for a tab could not be. */
const failures = new Map<string, ApiError>();
const replacedListeners = new Set<ReplacedListener>();

/**
 * Hears a chat tab move to a new host, before the old one ends with the pictures it keeps: what
 * the listener returns is waited for (a while), so it can put them on the new host first.
 */
export function onHostReplaced(listener: ReplacedListener): () => void {
  replacedListeners.add(listener);
  return () => replacedListeners.delete(listener);
}

function isChatTab(tabId: string): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  return tab?.kind === 'claude' && tab.chat;
}

/**
 * The tab's host as the background service has it now: null when it is gone, undefined when that
 * can't be said.
 */
async function latest(
  client: HostTarget['client'],
  host: ChatHost,
): Promise<ChatHost | null | undefined> {
  try {
    const hosts = await everyHost(client, host.instance);
    return hosts.find((other) => other.id === host.id) ?? null;
  } catch {
    return undefined;
  }
}

/**
 * Lets the listeners move what they keep, then ends the host the tab left, once its conversation
 * goes on: the background service takes that up from there. One it goes on in after all stays.
 */
async function retire(tabId: string, previous: ChatHost, next: ChatHost, target: HostTarget) {
  const isLeft = leaveHost(tabId, previous);
  const moves = [...replacedListeners].map((listener) =>
    Promise.resolve()
      .then(() => listener(tabId, previous, next))
      .catch((error: unknown) => console.error('Moving a chat tab to its new host failed.', error)),
  );
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    Promise.all(moves),
    new Promise((resolve) => {
      timer = setTimeout(resolve, MOVE_TIMEOUT_MS);
    }),
  ]);
  clearTimeout(timer);
  await isLeft;
  await endLeftHost(target.client, previous.id);
}

async function prepare(tabId: string, target: HostTarget): Promise<ChatHost | null> {
  const held = chatHostOf(tabId);
  let previous: ChatHost | null = null;
  let isGone = false;
  if (held) {
    const now = await latest(target.client, held);
    if (now && isHostUsable(now, target.appVersion)) {
      holdChatHost(tabId, now, target.client);
      return now;
    }
    // Its programs are gone, or another version of the app started them: a new host takes the
    // tab's record over, and the old one ends (`retire`).
    previous = now ?? null;
    isGone = now === null;
  }
  const tab = currentTabRecord(tabId);
  if (!tab) return null;
  const seq = recordSeq(tabId);
  // Read while the old host is still the tab's, so the chat's part comes along.
  const record = recordForNewHost(tabId, tab);
  let created: ChatHost;
  try {
    created = await target.client.call('chatHost.create', {
      instance: target.instance,
      cwd: useTerminalStore.getState().tabs[tabId]?.cwd ?? '',
      record: record as unknown as ChatRecord,
      ...saidProvider(tab.provider),
    });
  } catch (error) {
    // The background service holds as many as it can, or none at all: the tab says why. What waits
    // in its conversation is still in the host it has, which stays its own for the next try.
    failures.set(tabId, toApiError(error));
    if (isGone) releaseChatHost(tabId);
    return null;
  }
  if (!useTerminalStore.getState().tabs[tabId]) {
    // Closed while its host was being made.
    void target.client.call('chatHost.end', { host: created.id }).catch(() => {});
    releaseChatHost(tabId);
    forgetHostRecord(tabId);
    return null;
  }
  holdChatHost(tabId, created, target.client);
  noteRecordSaved(tabId, seq);
  if (previous) void retire(tabId, previous, created, target);
  return created;
}

/**
 * The host a chat tab's programs start in: the one it has while that still runs under this
 * version of the app, so starting again stays in the same host; otherwise a new one that takes
 * the tab's record over. Null for other tabs, and when the background service could not make
 * one (`hostErrorOf` says why).
 */
export function prepareChatHost(tabId: string, target: HostTarget): Promise<ChatHost | null> {
  if (!isChatTab(tabId)) return Promise.resolve(null);
  const running = preparing.get(tabId);
  if (running) return running;
  failures.delete(tabId);
  const done = prepare(tabId, target).finally(() => preparing.delete(tabId));
  preparing.set(tabId, done);
  return done;
}

/** Why no host could be made for the tab the last time one was asked for; null otherwise. */
export function hostErrorOf(tabId: string): ApiError | null {
  return failures.get(tabId) ?? null;
}
