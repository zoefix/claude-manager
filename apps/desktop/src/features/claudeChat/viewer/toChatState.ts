// A conversation the daemon runs, as the `ChatState` the chat's views read today: the viewer's
// contract state, the desktop's frame and this window's own state, put together. `ChatView`,
// `Composer`, `ChatTranscript` and the cards draw it as they draw the app's own engine's.
import type {
  ChatControls,
  ChatImage,
  ChatItem,
  DesktopTask,
  PermissionModeId,
  QueuedMessage,
} from '@/gen/proto';
import { withoutAttachmentNote } from '../attachmentNote';
import type { ChatMode, ChatState, QueuedPrompt, ChatItem as ShownItem } from '../chatModel';
import { imageExtension } from '../composerFiles';
import { modelRows } from '../modelCatalog';
import type { ChatViewer } from './chatViewer';
import { millis } from './decode';
import { isQueuePreview } from './limits';
import type { ProjectionWords } from './toCard';
import { type ItemContext, toChatItems } from './toChatItems';
import {
  type CardInput,
  cardInputsOf,
  type DesktopFields,
  desktopTasks,
  isClearingOf,
  toDesktopFields,
  toTask,
} from './toDesktopState';
import type { ChatViewState, SentImage } from './viewState';

export type { ProjectionWords } from './toCard';

const MODES: readonly ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypass', 'dontAsk'];
/** A queued image's file, which the daemon holds: this window has none of its own. */
const NO_FILE = new Blob([]);
/** The ids the engine counts, as `chatModel` counts its own. */
const COUNTED_ID = /^(?:user|notice|command|summary)-(\d+)$/;
const NO_ITEMS: readonly ShownItem[] = [];

interface Remembered<V> {
  deps: readonly unknown[];
  value: V;
}

/**
 * What `make` gave for `key` while `deps` are the same objects: a part of the state that did not
 * change stays the same object, so the views that read it do not draw it again.
 */
function remember<K extends object, V>(
  cache: WeakMap<K, Remembered<V>>,
  key: K,
  deps: readonly unknown[],
  make: () => V,
): V {
  const was = cache.get(key);
  if (was && was.deps.length === deps.length && was.deps.every((dep, at) => dep === deps[at])) {
    return was.value;
  }
  const value = make();
  cache.set(key, { deps, value });
  return value;
}

const tasksMade = new WeakMap<object, Remembered<ChatState['tasks']>>();
const waitingMade = new WeakMap<object, Remembered<QueuedPrompt[]>>();
const modelsMade = new WeakMap<object, Remembered<ReturnType<typeof modelsOf>>>();

function modeOf(mode: PermissionModeId | null | undefined): ChatMode | null {
  return MODES.find((known) => known === mode) ?? null;
}

function thumbnailUrl(image: ChatImage): string | null {
  if (!image.thumbnail || image.mediaType === 'unknown') return null;
  return `data:${image.mediaType};base64,${image.thumbnail}`;
}

/** This window's preview of an image it sent, else the daemon's thumbnail. */
const urlsBySent = new WeakMap<object, (image: ChatImage) => string | null>();
function imageUrlFor(sent: Readonly<Record<string, SentImage>>) {
  let url = urlsBySent.get(sent);
  if (!url) {
    url = (image: ChatImage) => sent[image.id]?.preview ?? thumbnailUrl(image);
    urlsBySent.set(sent, url);
  }
  return url;
}

interface DesktopParts {
  fields: DesktopFields;
  tasks: readonly DesktopTask[];
  byId: ReadonlyMap<string, DesktopTask>;
  cards: ReadonlyMap<string, CardInput>;
  isClearing: boolean;
}

const NO_DESKTOP = {};
const partsByDesktop = new WeakMap<object, DesktopParts>();
function desktopParts(desktop: object | null): DesktopParts {
  const frame = desktop ?? NO_DESKTOP;
  let parts = partsByDesktop.get(frame);
  if (!parts) {
    const tasks = desktopTasks(frame);
    const byId = new Map<string, DesktopTask>();
    for (const task of tasks) {
      byId.set(task.id, task);
      if (typeof task.cliId === 'string' && !byId.has(task.cliId)) byId.set(task.cliId, task);
    }
    parts = {
      fields: toDesktopFields(frame),
      tasks,
      byId,
      cards: cardInputsOf(frame),
      isClearing: isClearingOf(frame),
    };
    partsByDesktop.set(frame, parts);
  }
  return parts;
}

function waitingOf(queue: readonly QueuedMessage[], view: ChatViewState): QueuedPrompt[] {
  return queue.map((entry) => ({
    id: entry.id,
    // A long one comes as its start only.
    text: withoutAttachmentNote(entry.text, isQueuePreview(entry.text)),
    images: entry.images.map((image) => {
      const sent = view.sentImages[image.id];
      return {
        id: image.id,
        ext: sent?.ext ?? imageExtension(image.mediaType) ?? 'png',
        preview: sent?.preview ?? thumbnailUrl(image) ?? '',
        file: sent?.file ?? NO_FILE,
      };
    }),
    state: entry.isFailed ? 'failed' : 'waiting',
    ...(entry.stage ? { stage: entry.stage } : {}),
  }));
}

/** The models the conversation offers, and the efforts of the one it runs. */
function modelsOf({ modes, models, efforts }: ChatControls) {
  return {
    modelChoices: modelRows(models),
    // Before the conversation said anything it has no modes either.
    efforts: modes.length > 0 ? efforts : null,
  };
}

function nextIdOf(items: readonly ChatItem[]): number {
  let next = 1;
  for (const { id } of items) {
    const counted = COUNTED_ID.exec(id);
    if (counted) next = Math.max(next, Number(counted[1]) + 1);
  }
  return next;
}

export function toChatState(
  viewer: ChatViewer,
  view: ChatViewState,
  words: ProjectionWords,
): ChatState {
  const { status, controls } = viewer;
  const desktop = desktopParts(viewer.desktop);
  const context: ItemContext = {
    words,
    tasks: desktop.byId,
    cards: desktop.cards,
    provider: viewer.provider,
    imageUrl: imageUrlFor(view.sentImages),
  };
  // After `/clear`, until the conversation that goes on is named, the chat starts over at once,
  // as the app's own engine shows it: the old log's rows are no longer this tab's.
  const { isClearing } = desktop;
  const items = isClearing ? NO_ITEMS : toChatItems(viewer.entries, context);
  const turnStartedAt = status.isLive ? millis(status.turnStartedAt) : null;
  const isRunning = turnStartedAt !== null;
  const { fields } = desktop;
  // The status comes first: once it says that nothing goes on, the compaction is over too.
  const isReplying = status.isLive && status.state === 'replying';
  const compactingSince = isReplying ? fields.compactingSince : null;
  const { need } = status;
  const mode = modeOf(controls.mode);
  const asked = status.isLive && need?.kind === 'terminal' ? need : null;
  const menu = asked?.reason === 'menu' ? asked : null;
  // Of the dialogs that wait there, the daemon tells what is asked only of one before all else.
  const startPrompt = asked?.reason === 'dialog' ? (asked.prompt ?? null) : null;
  const pane = startPrompt && view.isAtStart ? 'terminal' : view.pane;
  return {
    ...fields,
    title: isClearing ? null : viewer.said.title,
    isTitlePasted: !isClearing && viewer.said.isPasted,
    cliTitle: isClearing ? null : view.cliTitle,
    phase: view.phase,
    reason: view.reason,
    pane,
    cli: view.cli,
    sessionId: viewer.chat.session,
    // Its past on the way: the view waits for it rather than offering a fresh start.
    isLoadingHistory: view.isLoadingHistory || viewer.loadingEarlier !== null || viewer.isOpening,
    hasDraft: view.hasDraft,
    items,
    isRunning: isRunning && !isClearing,
    turnStartedAt,
    turnTokens: status.turnTokens,
    nextId: nextIdOf(viewer.entries.map((entry) => entry.item)),
    mode: mode ?? 'default',
    isModeKnown: mode !== null,
    model: controls.model ?? null,
    effort: controls.effort ?? null,
    switchingMode: modeOf(controls.switching?.mode),
    switchingModel: controls.switching?.model ?? null,
    switchingEffort: controls.switching?.effort ?? null,
    pickedModel: controls.pickedModel ?? null,
    tasks: remember(tasksMade, desktop, [view.clearedTasks], () =>
      desktop.tasks.map((task) => toTask(task, view.clearedTasks)),
    ),
    ...remember(modelsMade, controls, [], () => modelsOf(controls)),
    sentImages: [],
    // Whatever waited in the terminal is in front of the person there.
    attention: pane === 'terminal' ? null : fields.attention,
    // The daemon knows when a menu of the CLI's own holds the terminal, and when it went.
    terminalMenu: menu !== null,
    terminalPrompt: menu?.prompt ?? null,
    startPrompt,
    worktree: view.worktree,
    hasAnnouncedWorktree: viewer.entries.some((entry) => entry.item.id === 'worktree-start'),
    waiting: remember(waitingMade, viewer.queue, [view.sentImages], () =>
      waitingOf(viewer.queue, view),
    ),
    awaitingTurn: isReplying && !isRunning && compactingSince === null,
    isQueuedHandover: false,
    compactingSince,
    modeBeforePlan: modeOf(viewer.modeBeforePlan),
    pendingRewind: view.pendingRewind,
    hasUnseenEnd: viewer.hasUnseenEnd,
    suggestion:
      isClearing || fields.suggestion === view.dismissedSuggestion ? null : fields.suggestion,
  };
}
