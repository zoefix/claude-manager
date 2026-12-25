// A tab on the daemon's engine as the `ChatState` its views read: the viewer's projection
// (`toChatState.ts`) with the whole texts fetched since, then what this window did and the daemon
// has not shown yet. Parts that did not change stay the same objects, so views do not redraw.
import type { ItemBody } from '@/gen/proto';
import type { ChatItem, ChatState, QueuedPrompt } from '../chatModel';
import { setOutput } from '../tasks/taskModel';
import type { ChatViewer } from './chatViewer';
import type { Answering, DaemonChatState, FullText, LocalNotice } from './daemonState';
import { type ProjectionWords, toChatState } from './toChatState';
import { cliOf } from './toDesktopState';
import type { ViewerEntry } from './viewerItems';

type Texts = Readonly<Record<string, FullText>>;

/** The body with its whole text, when the one fetched is for the length it says now. */
function filled(body: ItemBody, full: FullText): ItemBody | null {
  switch (body.kind) {
    case 'user':
    case 'assistant':
    case 'thinking': {
      if (body.textTotal !== full.total) return null;
      if (body.kind !== 'user' && body.isStreaming) return null;
      const { textTotal: _cut, ...rest } = body;
      return { ...rest, text: full.text };
    }
    case 'tool': {
      if (body.outputTotal !== full.total || body.state === 'running') return null;
      const { outputTotal: _cut, ...rest } = body;
      return { ...rest, output: full.text };
    }
    case 'card': {
      const { ask } = body;
      if (ask.kind === 'permission' && ask.detailTotal === full.total) {
        const { detailTotal: _cut, ...rest } = ask;
        return { ...body, ask: { ...rest, detail: full.text } };
      }
      if (ask.kind === 'planReview' && ask.planTotal === full.total) {
        const { planTotal: _cut, ...rest } = ask;
        return { ...body, ask: { ...rest, plan: full.text } };
      }
      return null;
    }
    default:
      return null;
  }
}

const filledEntries = new WeakMap<ViewerEntry, { full: FullText; entry: ViewerEntry }>();
const patched = new WeakMap<readonly ViewerEntry[], { texts: Texts; entries: ViewerEntry[] }>();

function withTexts(entries: readonly ViewerEntry[], texts: Texts): readonly ViewerEntry[] {
  if (Object.keys(texts).length === 0) return entries;
  const was = patched.get(entries);
  if (was?.texts === texts) return was.entries;
  let isChanged = false;
  const next = entries.map((entry) => {
    const full = texts[entry.item.id];
    if (!full) return entry;
    const made = filledEntries.get(entry);
    if (made?.full === full) {
      isChanged = true;
      return made.entry;
    }
    const body = filled(entry.item.body, full);
    if (!body) return entry;
    const shown = { ...entry, item: { ...entry.item, body } };
    filledEntries.set(entry, { full, entry: shown });
    isChanged = true;
    return shown;
  });
  const result = isChanged ? next : (entries as ViewerEntry[]);
  patched.set(entries, { texts, entries: result });
  return result;
}

const viewers = new WeakMap<ChatViewer, { texts: Texts; viewer: ChatViewer }>();

function viewerWithTexts(viewer: ChatViewer, texts: Texts): ChatViewer {
  const was = viewers.get(viewer);
  if (was?.texts === texts) return was.viewer;
  const entries = withTexts(viewer.entries, texts);
  const shown = entries === viewer.entries ? viewer : { ...viewer, entries };
  viewers.set(viewer, { texts, viewer: shown });
  return shown;
}

function noticeRow(notice: LocalNotice): ChatItem {
  const { id, code, detail, params, at } = notice;
  return {
    kind: 'notice',
    id,
    code,
    detail,
    ...(params ? { params } : {}),
    ...(at === undefined ? {} : { at }),
  };
}

type PlacedNotice = LocalNotice & { place: number };

const isPlaced = (notice: LocalNotice): notice is PlacedNotice => notice.place !== undefined;

/** The rows with each placed notice where its place falls among the entries the rows come from. */
function withPlaced(
  rows: readonly ChatItem[],
  placed: readonly PlacedNotice[],
  entries: readonly ViewerEntry[],
): ChatItem[] {
  const places = new Map(entries.map((entry) => [entry.item.id, entry.place]));
  const waiting = [...placed].sort((a, b) => a.place - b.place);
  const made: ChatItem[] = [];
  let next = 0;
  for (const row of rows) {
    const place = places.get(row.id);
    while (place !== undefined) {
      const notice = waiting[next];
      if (!notice || notice.place >= place) break;
      made.push(noticeRow(notice));
      next += 1;
    }
    made.push(row);
  }
  return [...made, ...waiting.slice(next).map(noticeRow)];
}

interface Local {
  answering: Readonly<Record<string, Answering>>;
  notices: readonly LocalNotice[];
}

const itemsMade = new WeakMap<
  readonly ChatItem[],
  { local: Local; entries: readonly ViewerEntry[]; items: readonly ChatItem[] }
>();

function withLocal(
  items: readonly ChatItem[],
  local: Local,
  entries: readonly ViewerEntry[],
): readonly ChatItem[] {
  const { answering, notices } = local;
  if (Object.keys(answering).length === 0 && notices.length === 0) return items;
  const was = itemsMade.get(items);
  if (
    was &&
    was.entries === entries &&
    was.local.answering === answering &&
    was.local.notices === notices
  ) {
    return was.items;
  }
  const shown = items.map((item) => {
    const answer = item.kind === 'request' ? answering[item.id] : undefined;
    if (!answer || item.kind !== 'request' || item.state !== 'pending') return item;
    if (answer.state === 'pending') return { ...item, isAnswering: true as const };
    return { ...item, state: answer.state, summary: answer.summary };
  });
  const placed = notices.filter(isPlaced);
  const after = notices.filter((notice) => !isPlaced(notice));
  const made = [
    ...(placed.length > 0 ? withPlaced(shown, placed, entries) : shown),
    ...after.map(noticeRow),
  ];
  itemsMade.set(items, { local, entries, items: made });
  return made;
}

const waitingMade = new WeakMap<
  readonly QueuedPrompt[],
  { withdrawing: readonly string[]; waiting: readonly QueuedPrompt[] }
>();

function withoutWithdrawn(
  waiting: readonly QueuedPrompt[],
  withdrawing: readonly string[],
): readonly QueuedPrompt[] {
  if (withdrawing.length === 0) return waiting;
  const was = waitingMade.get(waiting);
  if (was?.withdrawing === withdrawing) return was.waiting;
  const kept = waiting.filter((entry) => !withdrawing.includes(entry.id));
  waitingMade.set(waiting, { withdrawing, waiting: kept });
  return kept;
}

const tasksMade = new WeakMap<
  ChatState['tasks'],
  { outputs: DaemonChatState['taskOutputs']; tasks: ChatState['tasks'] }
>();

function withOutputs(
  tasks: ChatState['tasks'],
  outputs: DaemonChatState['taskOutputs'],
): ChatState['tasks'] {
  const read = Object.entries(outputs);
  if (read.length === 0) return tasks;
  const was = tasksMade.get(tasks);
  if (was?.outputs === outputs) return was.tasks;
  let shown = tasks;
  for (const [id, output] of read) shown = setOutput(shown, id, output);
  tasksMade.set(tasks, { outputs, tasks: shown });
  return shown;
}

/** The `ChatState` of a tab on the daemon's engine. */
export function projectDaemonChat(state: DaemonChatState, words: ProjectionWords): ChatState {
  const viewer = viewerWithTexts(state.viewer, state.texts);
  const cli = state.view.cli ?? cliOf(viewer.desktop);
  const view = cli === state.view.cli ? state.view : { ...state.view, cli };
  const base = toChatState(viewer, view, words);
  return {
    ...base,
    items: withLocal(base.items, state, viewer.entries),
    waiting: withoutWithdrawn(base.waiting, state.withdrawing) as QueuedPrompt[],
    tasks: withOutputs(base.tasks, state.taskOutputs),
    // Every viewer shares it: seen in one window, a phone, or another tab, it is seen here.
    hasUnseenEnd: viewer.status.isUnseen ?? base.hasUnseenEnd,
  };
}
