import { create } from 'zustand';
import type { ChatItem } from '../chatModel';
import { requestIdOf } from '../requestIds';
import {
  type HistoryItem,
  type HistoryMessage,
  historyChatItems,
  type SessionSummary,
} from './historyProtocol';

/** A bridge that hasn't answered by then has gone quiet; the view offers another try. */
const ANSWER_TIMEOUT_MS = 30_000;
const MAX_IMAGE_CHARS = 16 * 1024 * 1024;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

export interface SessionPreview {
  session: SessionSummary;
  requestId: string;
  state: 'loading' | 'ready' | 'failed';
  items: readonly ChatItem[];
  isPartial: boolean;
  /** It is what this computer kept of the conversation, up to then. */
  keptUntil?: string;
  /** Its agent has it no more: there is nothing to go on with. */
  isMissing?: true;
}

/** What comes of asking for one. */
export type PreviewAnswer = Omit<SessionPreview, 'session' | 'requestId'>;

export interface TabHistory {
  listState: 'idle' | 'loading' | 'ready' | 'failed';
  sessions: readonly SessionSummary[];
  isListPartial: boolean;
  preview: SessionPreview | null;
}

export const NO_SESSIONS: readonly SessionSummary[] = [];

export const NO_HISTORY: TabHistory = {
  listState: 'idle',
  sessions: NO_SESSIONS,
  isListPartial: false,
  preview: null,
};

interface HistoryStore {
  tabs: Record<string, TabHistory>;
  update(tabId: string, change: (history: TabHistory) => TabHistory): void;
  remove(tabId: string): void;
}

export const useHistoryStore = create<HistoryStore>()((set) => ({
  tabs: {},
  update(tabId, change) {
    set((state) => ({ tabs: { ...state.tabs, [tabId]: change(state.tabs[tabId] ?? NO_HISTORY) } }));
  },
  remove(tabId) {
    set((state) => {
      const { [tabId]: _removed, ...tabs } = state.tabs;
      return { tabs };
    });
  },
}));

type Purpose = 'list' | 'preview' | 'image' | 'copy';

export interface CopiedSession {
  id: string | null;
  prompt: string;
  images: number;
}

interface Pending {
  tabId: string;
  purpose: Purpose;
  /** Whose items these are, for what loads later on their behalf. */
  session: string;
  items: HistoryItem[];
  chunks: number;
  timer: number;
  image?: { parts: string[]; size: number; done: (blob: Blob | null) => void };
  copy?: (copied: CopiedSession | null) => void;
  /** Ends what is under way for it. */
  stop?: () => void;
}

const pending = new Map<string, Pending>();
let nextRequest = 1;

function finishList(tabId: string, change: Partial<TabHistory>): void {
  useHistoryStore.getState().update(tabId, (history) => ({ ...history, ...change }));
}

function finishPreview(tabId: string, requestId: string, change: Partial<SessionPreview>): void {
  useHistoryStore
    .getState()
    .update(tabId, (history) =>
      history.preview?.requestId === requestId
        ? { ...history, preview: { ...history.preview, ...change } }
        : history,
    );
}

function fail(requestId: string, request: Pending): void {
  if (request.copy) {
    request.copy(null);
  } else if (request.image) {
    request.image.done(null);
  } else if (request.purpose === 'list') {
    useHistoryStore.getState().update(request.tabId, (history) => ({
      ...history,
      // What was already listed is still good to show.
      listState: history.sessions.length > 0 ? 'ready' : 'failed',
    }));
  } else if (request.purpose === 'preview') {
    finishPreview(request.tabId, requestId, { state: 'failed' });
  }
}

function settle(requestId: string): Pending | undefined {
  const request = pending.get(requestId);
  if (request) {
    window.clearTimeout(request.timer);
    pending.delete(requestId);
    request.stop?.();
  }
  return request;
}

/** Registers a question for the bridge; what comes back is sorted out by `receiveHistory`. */
export function beginHistoryRequest(
  tabId: string,
  purpose: Exclude<Purpose, 'image'>,
  session = '',
): string {
  return addRequest(tabId, purpose, session);
}

/** Asks for a new session from part of this one; `done` gets it, or null if none was made. */
export function beginCopyRequest(
  tabId: string,
  done: (copied: CopiedSession | null) => void,
): string {
  return addRequest(tabId, 'copy', '', undefined, done);
}

/** Asks for one image; `done` gets it, or null if it can't be had. */
export function beginImageRequest(tabId: string, done: (blob: Blob | null) => void): string {
  return addRequest(tabId, 'image', '', { parts: [], size: 0, done });
}

/** `stop` ends what is under way for the request, once nobody waits for it any more. */
export function stopWith(requestId: string, stop: () => void): void {
  const request = pending.get(requestId);
  if (request) request.stop = stop;
  else stop();
}

/** What came of the preview, where it is not the bridge that reads it. */
export function answerPreview(requestId: string, answer: PreviewAnswer): void {
  const request = settle(requestId);
  if (request) finishPreview(request.tabId, requestId, answer);
}

/** Nobody waits for the answer any more. */
export function dropRequest(requestId: string): void {
  settle(requestId);
}

function addRequest(
  tabId: string,
  purpose: Purpose,
  session: string,
  image?: Pending['image'],
  copy?: Pending['copy'],
): string {
  const requestId = requestIdOf('h', nextRequest++);
  const timer = window.setTimeout(() => {
    const request = settle(requestId);
    if (request) fail(requestId, request);
  }, ANSWER_TIMEOUT_MS);
  pending.set(requestId, {
    tabId,
    purpose,
    session,
    items: [],
    chunks: 0,
    timer,
    ...(image ? { image } : {}),
    ...(copy ? { copy } : {}),
  });
  return requestId;
}

function decodeImage(parts: readonly string[], mediaType: string): Blob | null {
  const data = parts.join('');
  if (!BASE64.test(data)) return null;
  try {
    const raw = atob(data);
    const bytes = new Uint8Array(raw.length);
    for (let index = 0; index < raw.length; index += 1) bytes[index] = raw.charCodeAt(index);
    return new Blob([bytes], { type: mediaType });
  } catch {
    return null;
  }
}

/** Answers for a tab that is gone, or a preview since replaced, simply find nobody waiting. */
export function receiveHistory(tabId: string, message: HistoryMessage): void {
  const { requestId } = message;
  const request = pending.get(requestId);
  if (!request || request.tabId !== tabId) return;
  switch (message.type) {
    case 'history_list':
      settle(requestId);
      if (request.purpose === 'list') {
        finishList(tabId, {
          listState: 'ready',
          sessions: [...message.sessions].sort((a, b) => b.updatedAt - a.updatedAt),
          isListPartial: message.isPartial,
        });
      }
      return;
    case 'history_chunk':
      request.items.push(...message.items);
      request.chunks += 1;
      return;
    case 'history_end': {
      settle(requestId);
      // A chunk too big for the wire is dropped on the way; the count tells.
      const isPartial = message.isPartial || request.chunks !== message.chunks;
      const items = historyChatItems(request.items, request.session);
      if (request.purpose === 'preview') {
        finishPreview(tabId, requestId, { state: 'ready', items, isPartial });
      }
      return;
    }
    case 'session_copied':
      settle(requestId);
      request.copy?.({ id: message.id, prompt: message.prompt, images: message.images });
      return;
    case 'history_image_chunk': {
      const { image } = request;
      if (!image) return;
      image.parts.push(message.data);
      image.size += message.data.length;
      // Past any image the CLI would have sent, so nothing more is worth keeping.
      if (image.size > MAX_IMAGE_CHARS) {
        settle(requestId);
        fail(requestId, request);
      }
      return;
    }
    case 'history_image_end': {
      settle(requestId);
      const { image } = request;
      if (!image) return;
      image.done(
        image.parts.length === message.chunks ? decodeImage(image.parts, message.mediaType) : null,
      );
      return;
    }
    case 'history_failed':
      settle(requestId);
      fail(requestId, request);
  }
}

/** The conversation is gone, so nothing more will come. */
export function abandonHistoryRequests(tabId: string): void {
  for (const [requestId, request] of pending) {
    if (request.tabId !== tabId) continue;
    settle(requestId);
    fail(requestId, request);
  }
}

export function forgetHistory(tabId: string): void {
  abandonHistoryRequests(tabId);
  useHistoryStore.getState().remove(tabId);
}
