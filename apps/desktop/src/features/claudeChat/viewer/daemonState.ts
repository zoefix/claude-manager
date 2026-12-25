// What a window holds of one tab on the daemon's engine: the viewer's copy of the conversation,
// the tab's own state (`viewState.ts`), and what this window did that the daemon has not shown
// back yet. `daemonProjection.ts` makes the `ChatState` the views read from it.
import type { ChatRef } from '@/gen/proto';
import type { NoticeCode, PermissionState } from '../chatModel';
import type { Went } from '../draft/draftStore';
import type { TaskOutput } from '../tasks/taskModel';
import { applyViewerInput, type ChatViewer, createViewer } from './chatViewer';
import type { ViewerEntry } from './viewerItems';
import { type ChatViewState, INITIAL_VIEW } from './viewState';

/**
 * A card answered here: how it reads until the daemon's word on it comes. `pending` for an answer
 * whose outcome only the daemon knows (a sub-session's Start): the card waits, being answered.
 */
export interface Answering {
  state: PermissionState;
  summary: string;
}

export interface LocalNotice {
  id: string;
  code: NoticeCode;
  detail: string;
  /** The values it is said with, where `detail` does not hold them all. */
  params?: Readonly<Record<string, string>>;
  /** When it happened, for a notice that tells it (epoch milliseconds). */
  at?: number;
  /**
   * Where it stands among the viewer's entries, as their `place`: a notice about a point in the
   * conversation stays there as the conversation goes on. Without one it follows everything.
   */
  place?: number;
  /** What a button sent and may have gone, while nobody knows; the box keeps its own. */
  went?: Went;
}

/** An item's whole text, for the `total` its item gave when it was asked for. */
export interface FullText {
  text: string;
  total: number;
}

export interface DaemonChatState {
  viewer: ChatViewer;
  view: ChatViewState;
  answering: Readonly<Record<string, Answering>>;
  /** Queue entries taken back here, out of the list before the daemon says they left it. */
  withdrawing: readonly string[];
  notices: readonly LocalNotice[];
  /** Whole texts of items that held only their start (`chat.itemText`), by item id. */
  texts: Readonly<Record<string, FullText>>;
  /** What a running background command has written so far, by the CLI's id for the task. */
  taskOutputs: Readonly<Record<string, TaskOutput>>;
}

/** Local notices kept: the newest. */
const MAX_NOTICES = 20;

export function createDaemonChat(chat: ChatRef, view: ChatViewState = INITIAL_VIEW) {
  const state: DaemonChatState = {
    viewer: createViewer(chat),
    view,
    answering: {},
    withdrawing: [],
    notices: [],
    texts: {},
    taskOutputs: {},
  };
  return state;
}

/** The person saw how it stands: the viewer's own "not seen" goes. */
export function seeViewer(state: DaemonChatState): DaemonChatState {
  const { viewer } = applyViewerInput(state.viewer, { kind: 'seen' });
  return viewer === state.viewer ? state : { ...state, viewer };
}

export function withView(
  state: DaemonChatState,
  change: (view: ChatViewState) => ChatViewState,
): DaemonChatState {
  const view = change(state.view);
  return view === state.view ? state : { ...state, view };
}

let nextNotice = 1;

/** Notices about a point in the conversation: where it went on after it stopped, and how. */
export const PLACED: readonly NoticeCode[] = ['host_ended', 'full_access_ended'];

/**
 * Just after every entry held now. With none held yet, between the record's past, which joins
 * below memory's own items (`joinOlder`), and those items, whose places start at 0.
 */
function placeAfterHeld(entries: readonly ViewerEntry[]): number {
  return entries.reduce((last, entry) => Math.max(last, entry.place), -1) + 0.5;
}

export function withNotice(
  state: DaemonChatState,
  notice: Omit<LocalNotice, 'id'>,
): DaemonChatState {
  const added = { ...notice, id: `local-notice-${nextNotice++}` };
  return { ...state, notices: [...state.notices, added].slice(-MAX_NOTICES) };
}

export function addLocalNotice(
  state: DaemonChatState,
  code: NoticeCode,
  detail: string,
  at?: number,
): DaemonChatState {
  return withNotice(state, {
    code,
    detail,
    ...(at === undefined ? {} : { at }),
    ...(PLACED.includes(code) ? { place: placeAfterHeld(state.viewer.entries) } : {}),
  });
}

export function markAnswering(
  state: DaemonChatState,
  id: string,
  answering: Answering,
): DaemonChatState {
  return { ...state, answering: { ...state.answering, [id]: answering } };
}

/** What the daemon now says of the cards and the queue settles what this window guessed. */
export function settleLocal(state: DaemonChatState): DaemonChatState {
  const pending = new Set<string>();
  for (const entry of state.viewer.entries) {
    const { body } = entry.item;
    if (body.kind === 'card' && body.state.state === 'pending') pending.add(entry.item.id);
  }
  const answeringIds = Object.keys(state.answering);
  const kept = answeringIds.filter((id) => pending.has(id));
  const queued = new Set(state.viewer.queue.map((entry) => entry.id));
  const withdrawing = state.withdrawing.filter((id) => queued.has(id));
  if (kept.length === answeringIds.length && withdrawing.length === state.withdrawing.length) {
    return state;
  }
  const answering: Record<string, Answering> = {};
  for (const id of kept) answering[id] = state.answering[id] as Answering;
  return { ...state, answering, withdrawing };
}

export function withdraw(state: DaemonChatState, entry: string): DaemonChatState {
  return state.withdrawing.includes(entry)
    ? state
    : { ...state, withdrawing: [...state.withdrawing, entry] };
}

/** The daemon did not take an entry back after all: it shows again. */
export function unwithdraw(state: DaemonChatState, entry: string): DaemonChatState {
  return state.withdrawing.includes(entry)
    ? { ...state, withdrawing: state.withdrawing.filter((id) => id !== entry) }
    : state;
}

export function keepText(state: DaemonChatState, item: string, full: FullText): DaemonChatState {
  const was = state.texts[item];
  if (was?.text === full.text && was.total === full.total) return state;
  return { ...state, texts: { ...state.texts, [item]: full } };
}

/** Keeps what the task wrote; null when it could not be read, and what was read before stays. */
export function keepTaskOutput(state: DaemonChatState, task: string, text: string | null) {
  const was = state.taskOutputs[task];
  const isUnreadable = text === null;
  const next: TaskOutput = { text: text ?? was?.text ?? null, isUnreadable };
  if (was?.text === next.text && was.isUnreadable === isUnreadable) return state;
  return { ...state, taskOutputs: { ...state.taskOutputs, [task]: next } };
}
