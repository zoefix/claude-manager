// The `chat.watch` of a tab on the daemon's engine, for as long as the tab shows the conversation:
// what the stream brings goes to the viewer, and what the viewer asks for is done here (open again
// after the last event held, load older items). A stream that ends is opened again once it can
// be; a conversation the daemon can no longer run leaves the tab to its terminal, and of one that
// runs nowhere the past goes on being read here, where its agent's can be. What Claude asks the
// app itself (`appRequest`) is the daemon's to answer now: it goes unheard here.
import type { ChatSnapshot } from '@/gen/proto';
import { toApiError } from '@/ipc/errors';
import type { ApiError, ChatDesktop, ChatOpened } from '@/ipc/types';
import { logChatTab } from '../sessionLog';
import { followStarts } from '../subSession/subSessionAdopt';
import {
  isBare,
  openRequest,
  requestEarlier,
  type ViewerAction,
  type ViewerInput,
} from './chatViewer';
import { fillContent } from './daemonContent';
import {
  followAdded,
  followDesktop,
  followOpened,
  followStartPrompt,
  itemsAddedIn,
  startPromptSeen,
} from './daemonFollow';
import { type DaemonLink, followLink, linkOf, readerOf } from './daemonLink';
import { changeDaemonChat, daemonChatOf, feedViewer, withViewer } from './daemonStore';
import { isSameChat, readChatRef } from './decode';
import { endedByEngine } from './engineFailure';
import { noteFullAccessEnded } from './fullAccessEnded';
import { beginPast, readPast, saysMore } from './pastReader';
import { followPast } from './pastRetry';
import { settleUnheard } from './unqueue';
import { settleUnsure } from './unsureSend';
import { settleViewer } from './viewerOver';

/** Watches opened in a row that never delivered: then the tab gives up on the engine. */
const MAX_RETRIES = 5;
const RETRY_MS = 2000;

const tokens = new WeakMap<DaemonLink, object>();

const AFRESH = { epoch: null, after: null };
/**
 * Links whose cursor for older items the daemon no longer knew, opened afresh for a good one:
 * `asked` until its snapshot comes. Done once only, until a page came.
 */
const renewals = new WeakMap<DaemonLink, 'asked' | 'done'>();
/** Links whose tab holds more than the newest page: opened afresh, it would lose the rest. */
const pagedBack = new WeakSet<DaemonLink>();

/** Opens the tab's watch: after the last event held, or for a snapshot. */
export function watchChat(tabId: string, at?: { epoch: string | null; after: number | null }) {
  const link = linkOf(tabId);
  const state = daemonChatOf(tabId);
  if (!link || !state) return;
  link.watch?.close();
  link.watch = null;
  link.isOpen = false;
  const token = {};
  tokens.set(link, token);
  const isCurrent = () => linkOf(tabId) === link && tokens.get(link) === token;
  const { epoch, after } =
    at ?? (renewals.get(link) === 'asked' ? AFRESH : openRequest(state.viewer));
  const params = {
    chat: link.chat,
    ...(epoch !== null ? { epoch } : {}),
    ...(after !== null ? { after } : {}),
    place: 'tab' as const,
  };
  link.watch = link.calls.watch(params, {
    onWatching: (viewer) => {
      if (isCurrent()) link.viewer = viewer;
    },
    onOpened: (opened: ChatOpened) => {
      if (!isCurrent()) return;
      link.isOpen = true;
      const isSnapshot = opened.kind === 'snapshot';
      if (isSnapshot) followNamed(tabId, link, opened.chat);
      const before = nextOf(tabId);
      const held = daemonChatOf(tabId);
      const seen = startPromptSeen(tabId);
      take(tabId, { kind: 'opened', opened });
      const isRenewed = isSnapshot && renewals.get(link) === 'asked';
      if (isRenewed) renewals.set(link, 'done');
      if (isSnapshot && !isTaken(tabId, opened)) {
        // Shown now, the tab would pass for a new conversation: it opens again instead.
        logChatTab(tabId, 'a chat tab could not take its snapshot', { reason: 'unreadable' });
        letWatchGo(link);
        later(tabId, link);
        return;
      }
      link.retries = 0;
      followStartPrompt(tabId, seen);
      if (isSnapshot) {
        noteFullAccessEnded(tabId, held);
        followOpened(tabId);
      } else followAdded(tabId, itemsAddedIn(opened, before, nextOf(tabId)));
      if (isRenewed) askEarlier(tabId);
      followStarts(tabId);
    },
    onEvents: (batch) => {
      if (!isCurrent()) return;
      link.retries = 0;
      const before = daemonChatOf(tabId)?.viewer.next ?? 0;
      const seen = startPromptSeen(tabId);
      take(tabId, { kind: 'events', batch });
      followStartPrompt(tabId, seen);
      followAdded(tabId, itemsAddedIn(batch, before, nextOf(tabId)));
      followStarts(tabId);
    },
    onDesktop: (desktop: ChatDesktop) => {
      if (!isCurrent()) return;
      const was = daemonChatOf(tabId)?.viewer.desktop ?? null;
      take(tabId, { kind: 'desktop', desktop });
      followDesktop(tabId, was, desktop);
    },
    onFollowed: ({ chat }) => {
      if (!isCurrent()) return;
      followLink(link, chat);
      take(tabId, { kind: 'followed', chat });
    },
    onEnd: (error) => {
      if (!isCurrent()) return;
      link.watch = null;
      link.isOpen = false;
      onEnd(tabId, link, error);
    },
  });
}

const nextOf = (tabId: string) => daemonChatOf(tabId)?.viewer.next ?? 0;

/**
 * The answer to the tab's own watch is its conversation, by whatever name: one that went on as
 * another while nothing was watched (`/clear`, a fork named) is followed there.
 */
function followNamed(tabId: string, link: DaemonLink, named: unknown): void {
  const chat = readChatRef(named);
  const viewer = daemonChatOf(tabId)?.viewer;
  if (!chat || !viewer) return;
  if (isSameChat(chat, viewer.chat) || isSameChat(chat, viewer.following)) return;
  followLink(link, chat);
  take(tabId, { kind: 'followed', chat });
}

/** Whether the viewer stands where the snapshot does: one it cannot read leaves it as it was. */
function isTaken(tabId: string, { epoch, next }: ChatSnapshot): boolean {
  const viewer = daemonChatOf(tabId)?.viewer;
  return viewer !== undefined && viewer.epoch === epoch && viewer.next === next;
}

function letWatchGo(link: DaemonLink): void {
  tokens.delete(link);
  link.watch?.close();
  link.watch = null;
  link.isOpen = false;
}

function take(tabId: string, input: ViewerInput): void {
  // Of one that is only read nobody can say what became of a message, but that it is there.
  const isRead = readerOf(tabId)?.isReader === true;
  for (const action of feedViewer(tabId, input)) carryOut(tabId, action);
  settleUnsure(tabId, input.kind === 'opened' && !isRead);
  void settleUnheard(tabId);
  fillContent(tabId);
  followPast(tabId, askEarlier);
}

/**
 * Reads what was said in a conversation that runs nowhere, from its end: again, once it may say
 * more than what is held. What was held stays until that comes; a tab that only tells how its
 * conversation ended goes on telling that until there is more to show.
 */
export function openPast(tabId: string): void {
  if (!readerOf(tabId)?.isReader) return;
  feedViewer(tabId, { kind: 'opening' });
  readPast(tabId, (input) => {
    const reader = readerOf(tabId);
    if (reader && !daemonChatOf(tabId)) {
      if (!saysMore(input)) return;
      beginPast(tabId, reader.chat);
      feedViewer(tabId, { kind: 'opening' });
    }
    take(tabId, input);
    // One it cannot read: shown as it is, it would pass for a new conversation.
    if (daemonChatOf(tabId)?.viewer.isOpening) take(tabId, { kind: 'unopened', code: 'internal' });
    // Told of as it stood by one that runs after all: here nothing of it goes on.
    changeDaemonChat(tabId, (state) => withViewer(state, settleViewer(state.viewer, Date.now())));
    const link = readerOf(tabId);
    if (link && input.kind === 'opened') pagedBack.delete(link);
    if (!link || renewals.get(link) !== 'asked') return;
    if (input.kind !== 'opened') renewals.delete(link);
    else {
      renewals.set(link, 'done');
      askEarlier(tabId);
    }
  });
}

/**
 * The account runs: what its being stopped kept away can be asked for, and what the computer kept
 * of the conversation gives way to its own record, unless the person has gone back in it.
 */
export function reachPast(tabId: string): void {
  const link = readerOf(tabId);
  if (!link?.isReader) return;
  const viewer = daemonChatOf(tabId)?.viewer;
  if (viewer) take(tabId, { kind: 'reachable' });
  if (!viewer || isBare(viewer) || (viewer.kept && !pagedBack.has(link))) openPast(tabId);
}

function carryOut(tabId: string, action: ViewerAction): void {
  switch (action.kind) {
    case 'reopen':
      watchChat(tabId, { epoch: action.epoch, after: action.after });
      return;
    case 'loadEarlier':
      void loadEarlier(tabId, action.cursor);
      return;
    case 'ended':
      endedByEngine(tabId, action.reason);
      return;
    case 'followed': {
      const link = linkOf(tabId);
      if (link) followLink(link, action.chat);
      return;
    }
    default:
      // `cleared`: the stream follows the conversation that goes on, and says so.
      return;
  }
}

async function loadEarlier(tabId: string, cursor: string): Promise<void> {
  const link = readerOf(tabId);
  if (!link) return;
  let input: ViewerInput;
  try {
    input = { kind: 'earlier', cursor, page: await link.calls.items({ chat: link.chat, cursor }) };
  } catch (error) {
    const { code } = toApiError(error);
    input = { kind: 'earlierFailed', cursor, code, ...(link.isReader ? { isOver: true } : {}) };
  }
  if (readerOf(tabId) !== link) return;
  const isAwaited = daemonChatOf(tabId)?.viewer.loadingEarlier === cursor;
  take(tabId, input);
  if (input.kind === 'earlier') {
    renewals.delete(link);
    pagedBack.add(link);
  } else if (isAwaited && input.code === 'invalid_request') renewCursor(tabId, link);
}

/** Opens the conversation afresh: its snapshot comes with a cursor the daemon knows. */
function renewCursor(tabId: string, link: DaemonLink): void {
  if (renewals.has(link)) return;
  renewals.set(link, 'asked');
  if (link.isReader) openPast(tabId);
  else watchChat(tabId);
}

/**
 * The person asks for older items: above the oldest held, or once more for a past that did not
 * come, which is then asked for again as soon as at first.
 */
export function showEarlier(tabId: string): void {
  readerOf(tabId)?.stopPast?.();
  askEarlier(tabId);
}

/** Asks for the items before the oldest held, if there are any and none are on their way. */
function askEarlier(tabId: string): void {
  const viewer = daemonChatOf(tabId)?.viewer;
  // Of one that is only read, nothing has come yet: there is no cursor to ask with.
  if (readerOf(tabId)?.isReader && viewer && isBare(viewer)) {
    openPast(tabId);
    return;
  }
  let actions: readonly ViewerAction[] = [];
  changeDaemonChat(tabId, (state) => {
    const step = requestEarlier(state.viewer);
    actions = step.actions;
    return step.viewer === state.viewer ? state : { ...state, viewer: step.viewer };
  });
  for (const action of actions) carryOut(tabId, action);
}

/** Watches again once the connection is back. */
function whenConnected(tabId: string, link: DaemonLink): void {
  if (link.client.connectionState() === 'connected') {
    later(tabId, link);
    return;
  }
  link.stopWaiting?.();
  const stop = link.client.onConnectionChange((state) => {
    if (state !== 'connected') return;
    stop();
    link.stopWaiting = null;
    if (linkOf(tabId) === link && link.watch === null) watchChat(tabId);
  });
  link.stopWaiting = stop;
}

function later(tabId: string, link: DaemonLink): void {
  link.retries += 1;
  if (link.retries > MAX_RETRIES) {
    endedByEngine(tabId, 'failed');
    return;
  }
  setTimeout(() => {
    if (linkOf(tabId) === link && link.watch === null) watchChat(tabId);
  }, RETRY_MS);
}

function onEnd(tabId: string, link: DaemonLink, error: ApiError): void {
  logChatTab(tabId, "a chat tab's watch ended", { code: error.code });
  switch (error.code) {
    case 'disconnected':
      whenConnected(tabId, link);
      return;
    case 'busy':
      later(tabId, link);
      return;
    case 'invalid_request':
      endedByEngine(tabId, error.params?.reason === 'unsupported' ? 'unsupported' : 'failed');
      return;
    case 'not_found':
    case 'instance_not_running':
      // The conversation's programs are gone: the tab says so as its host does.
      endedByEngine(tabId, 'exited');
      return;
    default:
      endedByEngine(tabId, 'failed');
  }
}
