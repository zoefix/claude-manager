// The viewer's items as the rows the transcript draws today (`chatModel.ts`'s `ChatItem`). Each
// item is made once and kept while neither it nor what it depends on changed, so rows that did
// not change stay the same objects, as the app's own reducer keeps them.
import type { ChatImage, ChatItem, DesktopTask, ItemBody, ToolDetail } from '@/gen/proto';
import { withoutAttachmentNote } from '../attachmentNote';
import type { NoticeCode, ChatItem as ShownItem, ToolItem, ToolState } from '../chatModel';
import { readLimit } from '../limit/limitModel';
import { readsImagesOnSight, type SaidProvider } from '../provider';
import type { TaskKind } from '../tasks/taskModel';
import { taskKindOf } from '../tasks/taskModel';
import type { ToolDetail as ShownDetail } from '../toolDetail';
import { millis } from './decode';
import { type ProjectionWords, toRequest } from './toCard';
import type { CardInput } from './toDesktopState';
import type { ViewerEntry } from './viewerItems';

export interface ItemContext {
  words: ProjectionWords;
  /** The desktop's tasks, by the call that started each and by the CLI's id. */
  tasks: ReadonlyMap<string, DesktopTask>;
  /** What each waiting permission card's tool was given, by the card's id. */
  cards: ReadonlyMap<string, CardInput>;
  /** Whose agent the conversation is with. */
  provider?: SaidProvider;
  /** Where an image's thumbnail is drawn from; null when there is nothing to draw. */
  imageUrl(image: ChatImage): string | null;
}

/** The notices the transcript words; the contract sends these codes (`item.rs`, `notice`). */
const NOTICE_CODES: readonly NoticeCode[] = [
  'history_failed',
  'history_partial',
  'turn_error',
  'turn_stopped',
  'turn_stopped_for_person',
  'events_lost',
  'submit_failed',
  'submit_blocked',
  'image_failed',
  'plan_mode_failed',
  'mode_switch_failed',
  'engine_switch_failed',
  'model_reread',
  'effort_reread',
  'turn_interrupted',
  'turn_not_started',
  'codex_retrying',
  'codex_elicitation',
  'codex_permissions_refused',
  'codex_plan_go_ahead',
  'codex_compacted',
  'codex_warning',
];

/** A `turn_error`'s `kind`, when a used-up limit ended the turn. */
const USAGE_LIMIT = 'usage_limit';

const TOOL_STATES: Record<string, ToolState> = {
  running: 'running',
  done: 'done',
  error: 'error',
  stopped: 'stopped',
};

const TASK_KINDS: readonly TaskKind[] = ['agent', 'shell', 'monitor', 'workflow', 'other'];

function shownDetail(detail: ToolDetail | undefined): ShownDetail | undefined {
  switch (detail?.kind) {
    case 'bash':
    case 'patch':
    case 'sources':
      return detail;
    case 'fetch':
      return {
        kind: 'fetch',
        url: detail.url,
        code: detail.code ?? null,
        bytes: detail.bytes ?? null,
      };
    case 'image':
      return detail.mediaType === 'unknown'
        ? undefined
        : {
            kind: 'image',
            mediaType: detail.mediaType,
            data: detail.data ?? null,
            bytes: detail.bytes ?? null,
          };
    default:
      return undefined;
  }
}

function toTool(
  entry: ViewerEntry,
  call: Extract<ItemBody, { kind: 'tool' }>,
  context: ItemContext,
) {
  const startedAt = millis(entry.item.at);
  // When it came back, as the daemon says or as this viewer saw it; a call a turn's end settled
  // has no output and shows no end time, as the app's own reducer draws it.
  const isBack = call.state !== 'running' && call.output !== undefined;
  const endedAt = (isBack ? millis(call.endedAt) : null) ?? entry.endedAt;
  const detail = shownDetail(call.detail);
  const isTask = taskKindOf(call.name, call.input) !== null || context.tasks.has(call.call);
  const tool: ToolItem = {
    kind: 'tool',
    id: entry.item.id,
    tool: call.name,
    input: call.input,
    state: TOOL_STATES[call.state] ?? 'stopped',
    output: call.output ?? '',
    ...(startedAt === null ? {} : { startedAt }),
    ...(endedAt === null ? {} : { endedAt }),
    ...(detail ? { detail } : {}),
    ...(call.isBlocked ? { blocked: 'worktree' as const } : {}),
    ...(call.isRefused ? { isRefused: true as const } : {}),
    ...(isTask ? { isTask: true as const } : {}),
    ...(call.detail?.kind === 'agent'
      ? { agentRun: { model: call.detail.model, effort: call.detail.effort ?? null } }
      : {}),
  };
  return tool;
}

function toTaskResult(
  { id, at }: ChatItem,
  body: Extract<ItemBody, { kind: 'taskResult' }>,
  context: ItemContext,
): ShownItem {
  const task = context.tasks.get(body.task);
  const started = millis(task?.startedAt);
  const ended = millis(task?.endedAt);
  const endedAt = ended ?? millis(at);
  return {
    kind: 'task_result',
    id,
    taskId: body.task,
    taskKind: TASK_KINDS.find((kind) => kind === task?.kind) ?? 'other',
    title: body.title,
    ...(body.state === 'unknown' ? { state: 'done', isUntold: true } : { state: body.state }),
    summary: body.summary,
    durationMs: started !== null && ended !== null ? ended - started : null,
    ...(endedAt === null ? {} : { endedAt }),
    ...(task?.result ? { output: task.result } : {}),
  };
}

/** A turn's cost as the CLI reported it: only a number that can be one. */
function isCost(value: number | undefined): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value >= 0;
}

/** What a viewer that cannot draw an item shows of it: its plain text, if it came with one. */
function fallbackOf(item: ChatItem): ShownItem | null {
  return item.fallback ? { kind: 'command', id: item.id, name: '', text: item.fallback } : null;
}

type ShownImages = Pick<Extract<ShownItem, { kind: 'user' }>, 'images' | 'pastImages'>;

/** One not fetched yet is left out until it is, but where the row that shows it fetches it. */
function shownImages(images: readonly ChatImage[], context: ItemContext): ShownImages {
  const all = images.map((image) => ({ id: image.id, url: context.imageUrl(image) }));
  const ready = all.flatMap(({ url }) => url ?? []);
  return ready.length < all.length && readsImagesOnSight(context.provider)
    ? { images: [], pastImages: all }
    : { images: ready };
}

function toShown(entry: ViewerEntry, context: ItemContext): ShownItem | null {
  const { item } = entry;
  const { body, id } = item;
  switch (body.kind) {
    case 'user': {
      return {
        kind: 'user',
        id,
        text: withoutAttachmentNote(body.text, body.textTotal !== undefined),
        ...shownImages(body.images, context),
        ...(body.ref ? { ref: body.ref } : {}),
        ...(body.fromQueue ? { fromQueue: true } : {}),
        ...(body.isReport ? { isReport: true } : {}),
      };
    }
    case 'assistant':
      return { kind: 'assistant', id, text: body.text };
    case 'thinking': {
      const startedAt = millis(item.at) ?? 0;
      return {
        kind: 'thinking',
        id,
        text: body.text,
        startedAt,
        endedAt: millis(body.endedAt) ?? entry.endedAt ?? startedAt,
      };
    }
    case 'tool':
      return toTool(entry, body, context);
    case 'card': {
      const { words, cards, provider } = context;
      return toRequest(id, body, words, cards.get(id), provider) ?? fallbackOf(item);
    }
    case 'notice': {
      const code = NOTICE_CODES.find((known) => known === body.code);
      if (!code) return fallbackOf(item);
      const { detail, lost, tasks, state, half_said: halfSaid } = body.params;
      // A connection that did not come back is told by how the turn ended, unless it cut a reply.
      if (code === 'codex_retrying' && state === 'over' && halfSaid !== 'true') return null;
      const limit = body.params.kind === USAGE_LIMIT ? readLimit(body.params) : null;
      const isToldByParams =
        code.startsWith('codex_') || (code === 'image_failed' && 'reason' in body.params);
      return {
        kind: 'notice',
        id,
        code,
        detail: detail ?? lost ?? tasks ?? '',
        ...(limit ? { limit } : {}),
        ...(isToldByParams ? { params: body.params } : {}),
      };
    }
    case 'turnEnd':
      return {
        kind: 'turn_summary',
        id,
        files: body.files.length,
        durationMs: body.durationMs ?? null,
        tokens: body.tokens ?? null,
        costUsd: isCost(body.costUsd) ? body.costUsd : null,
      };
    case 'command':
      return { kind: 'command', id, name: body.name, text: body.text };
    case 'worktree':
      if (body.change === 'unknown') return fallbackOf(item);
      return {
        kind: 'worktree',
        id,
        change: body.change,
        name: body.name,
        branch: body.branch ?? null,
        base: body.change === 'created' && body.base !== 'unknown' ? (body.base ?? null) : null,
        defaultBranch: body.change === 'created' ? (body.defaultBranch ?? null) : null,
      };
    case 'taskResult':
      return toTaskResult(item, body, context);
    default:
      return fallbackOf(item);
  }
}

interface Made {
  context: ItemContext;
  isTask: boolean;
  shown: ShownItem | null;
}

const made = new WeakMap<ViewerEntry, Made>();

/** Whether a row made in `was` still stands in `context`: only what the item reads counts. */
function isStill(entry: ViewerEntry, was: Made, context: ItemContext, isTask: boolean): boolean {
  const { body } = entry.item;
  switch (body.kind) {
    case 'user':
      return body.images.length === 0 || was.context.imageUrl === context.imageUrl;
    case 'card':
      return (
        was.context.words === context.words &&
        was.context.cards.get(entry.item.id) === context.cards.get(entry.item.id)
      );
    case 'tool':
      return was.isTask === isTask;
    case 'taskResult':
      return was.context.tasks === context.tasks;
    default:
      return true;
  }
}

const listed = new WeakMap<readonly ViewerEntry[], readonly ShownItem[]>();

/** The rows of `entries`, in their order: the same list while every row is the same. */
export function toChatItems(
  entries: readonly ViewerEntry[],
  context: ItemContext,
): readonly ShownItem[] {
  const rows = rowsOf(entries, context);
  const was = listed.get(entries);
  if (was && was.length === rows.length && was.every((row, at) => row === rows[at])) return was;
  listed.set(entries, rows);
  return rows;
}

function rowsOf(entries: readonly ViewerEntry[], context: ItemContext): ShownItem[] {
  const rows: ShownItem[] = [];
  for (const entry of entries) {
    const { body } = entry.item;
    const isTask = body.kind === 'tool' && context.tasks.has(body.call);
    const was = made.get(entry);
    const isSame = was !== undefined && isStill(entry, was, context, isTask);
    const shown = isSame ? was.shown : toShown(entry, context);
    if (!isSame) made.set(entry, { context, isTask, shown });
    if (shown) rows.push(shown);
  }
  return rows;
}
