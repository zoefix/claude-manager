// Each tab on the daemon's engine as this window reaches it: the conversation it shows (the latest
// after `/clear`), its host, its `chat.watch` and the daemon's id for it as a viewer, and the
// calls every action goes through. Every person's action gets a key of its own, which a retry
// sends again so the daemon does it once (`protocol.md`, 指令). A conversation that runs nowhere
// is still read through one, where its agent's past can be read at any time.
import type { ChatCalls } from '@/ipc/chat';
import type { ChatWatch, DaemonClient } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import type { ChatRef } from '@/ipc/types';

export type LinkClient = Pick<DaemonClient, 'call' | 'onConnectionChange' | 'connectionState'>;

export interface DaemonLink {
  readonly tabId: string;
  readonly calls: ChatCalls;
  readonly client: LinkClient;
  readonly instance: string;
  readonly host: string;
  /** What the daemon said it can do, in its `chat.hello`. */
  readonly capabilities: readonly string[];
  chat: ChatRef;
  /**
   * What a fork goes by until its plugin names its own session (`chat.start` answers with it):
   * never a session to take up, and gone once the watch says `followed`.
   */
  standIn: ChatRef | null;
  watch: ChatWatch | null;
  /** The watch said where the conversation stands, and goes on: what shows here is up to date. */
  isOpen: boolean;
  /** The daemon's id for this window's tab as a viewer, once the watch said it. */
  viewer: string | null;
  /** The conversation runs nowhere: what was said in it is read through this, and nothing sent. */
  readonly isReader: boolean;
  /** The tab let go of the conversation: nothing more is asked or watched. */
  isOver: boolean;
  /** Watches opened since the last one that delivered anything. */
  retries: number;
  /** What undoes the wait for the connection to come back, while one is set up. */
  stopWaiting: (() => void) | null;
  /** What stops asking again for a past that did not come, while that goes on (`pastRetry.ts`). */
  stopPast: (() => void) | null;
}

const links = new Map<string, DaemonLink>();

/** What the tab's past is read through: also once its conversation runs nowhere. */
export function readerOf(tabId: string): DaemonLink | null {
  const link = links.get(tabId);
  return link && !link.isOver ? link : null;
}

/** The conversation that runs in the tab; null for one that is only read. */
export function linkOf(tabId: string): DaemonLink | null {
  const link = readerOf(tabId);
  return link?.isReader ? null : link;
}

export function putLink(
  link: Omit<
    DaemonLink,
    | 'watch'
    | 'isOpen'
    | 'viewer'
    | 'isReader'
    | 'isOver'
    | 'retries'
    | 'stopWaiting'
    | 'stopPast'
    | 'standIn'
  > & {
    standIn?: ChatRef | null;
    isReader?: boolean;
  },
): DaemonLink {
  dropLink(link.tabId);
  const made: DaemonLink = {
    ...link,
    standIn: link.standIn ?? null,
    isReader: link.isReader ?? false,
    watch: null,
    isOpen: false,
    viewer: null,
    isOver: false,
    retries: 0,
    stopWaiting: null,
    stopPast: null,
  };
  links.set(link.tabId, made);
  return made;
}

/** Lets the conversation go: its watch closes, and nothing it asked for lands any more. */
export function dropLink(tabId: string): void {
  const link = links.get(tabId);
  if (!link) return;
  links.delete(tabId);
  link.isOver = true;
  link.stopWaiting?.();
  link.stopPast?.();
  link.watch?.close();
  link.watch = null;
}

/** The conversation is over: it is watched no more, and what was said in it can still be read. */
export function endLink(tabId: string): void {
  const link = linkOf(tabId);
  if (link) putLink({ ...link, isReader: true });
}

/** The conversation went on as `chat` (`/clear`, or a fork named): the tab follows it. */
export function followLink(link: DaemonLink, chat: ChatRef): void {
  link.chat = chat;
  link.standIn = null;
}

/** Whether `session` is the tab's fork's stand-in, never one to take up again. */
export function isStandIn(tabId: string, session: string | null): boolean {
  const standIn = readerOf(tabId)?.standIn;
  return standIn !== null && standIn !== undefined && standIn.session === session;
}

/** A key for one action of the person's: 1–64 of `[A-Za-z0-9_-]`. */
export function actionKey(kind: string): string {
  return `${kind}-${crypto.randomUUID()}`.slice(0, 64);
}

/** The connection dropped: the same key is sent once more, and the daemon does it once. */
export function isDisconnected(error: unknown): boolean {
  return toApiError(error).code === 'disconnected';
}

/** Resolves once the connection is there: false when the tab let the conversation go meanwhile. */
export function whenBack(link: DaemonLink): Promise<boolean> {
  if (link.isOver || link.client.connectionState() === 'connected') {
    return Promise.resolve(!link.isOver);
  }
  return new Promise((resolve) => {
    const stop = link.client.onConnectionChange((state) => {
      if (state !== 'connected' && !link.isOver) return;
      stop();
      resolve(!link.isOver);
    });
  });
}

const RETRY_MS = 1500;

/** Runs a keyed call, once more after a failure that may pass. */
export async function withRetry<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    if (!isDisconnected(error)) throw error;
    await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
    return call();
  }
}

/**
 * Runs a keyed call on the conversation the tab shows; once more, on the one it shows now, when
 * the daemon said the conversation went on under another name meanwhile (`otherChat`: a fork
 * named while the call was on its way). The daemon refuses such a call before it looks at its
 * key, so the same key goes again.
 */
export async function onCurrentChat<T>(
  link: DaemonLink,
  call: (chat: ChatRef) => Promise<T>,
): Promise<T> {
  const sent = link.chat;
  try {
    return await withRetry(() => call(sent));
  } catch (error) {
    const isOther = toApiError(error).params?.reason === 'otherChat';
    if (!isOther || link.chat === sent || link.isOver) throw error;
    return withRetry(() => call(link.chat));
  }
}
