// The questions the chat asks a session's bridge (files, notes, past sessions, titles, pictures,
// a task's output, a copy of the session, its worktrees), asked through the daemon's `chat.ask`.
// The bridge's lines come back in its own shape, each given the id the asker is waiting on, and go
// to whoever follows them. A question that cannot be asked is answered as the bridge fails one.

import type { ChatQuestion, ChatRef, DesktopTask } from '@/gen/proto';
import type { ChatCalls } from '@/ipc/chat';
import { toApiError } from '@/ipc/errors';
import { receiveHistory } from '../history/historyStore';
import { type BridgeCommand, type BridgeMessage, parseBridgeLine } from '../protocol';
import { isTitleAnswer, receiveSessionTitle } from '../sessionTitle';
import type { BackgroundTask } from '../tasks/taskModel';
import { isRecord } from '../wireValues';
import {
  abandonWorktreeRequests,
  type BridgePort,
  receiveWorktree,
} from '../worktree/worktreeRequests';
import { type DaemonLink, linkOf, onCurrentChat } from './daemonLink';
import { keepTaskOutput } from './daemonState';
import { changeDaemonChat } from './daemonStore';
import { toTask } from './toDesktopState';

const FAILURES: Readonly<Record<string, string>> = {
  list_files: 'files_failed',
  notes_folder: 'notes_failed',
  list_sessions: 'history_failed',
  read_session: 'history_failed',
  read_title: 'history_failed',
  read_image: 'history_failed',
  copy_session: 'history_failed',
  repo_info: 'worktree_failed',
  list_worktrees: 'worktree_failed',
  worktree_status: 'worktree_failed',
  worktree_remove: 'worktree_failed',
  worktree_ignore: 'worktree_failed',
  worktree_release: 'worktree_failed',
};

const ASKED: ReadonlySet<string> = new Set([
  ...Object.keys(FAILURES),
  'notes_member',
  'read_mcp',
  'read_task_output',
]);

/** Whether `chat.ask` takes the command: what a bridge answers with lines of its own. */
export function isAskable(command: BridgeCommand): boolean {
  return ASKED.has(command.type);
}

interface AskTarget {
  calls: ChatCalls;
  chat: () => ChatRef;
}

/** How long a conversation that shows already may take until its bridge is up. */
const UP_WITHIN_MS = 25_000;
const UP_AGAIN_MS = 400;

/** Puts a question that comes with the conversation itself, again until its bridge is up. */
async function onceUp<T>(put: () => Promise<T>): Promise<T> {
  const until = Date.now() + UP_WITHIN_MS;
  for (;;) {
    try {
      return await put();
    } catch (error) {
      const isEarly = toApiError(error).params?.reason === 'notReady';
      if (!isEarly || Date.now() >= until) throw error;
    }
    await new Promise((resolve) => setTimeout(resolve, UP_AGAIN_MS));
  }
}

/** The lines the bridge answered with, each carrying `requestId`; null when it could not ask. */
async function repliesTo(
  target: AskTarget,
  command: BridgeCommand,
): Promise<BridgeMessage[] | null> {
  const { requestId, ...question } = command as BridgeCommand & { requestId?: string };
  const put = () =>
    target.calls.ask({ chat: target.chat(), question: question as unknown as ChatQuestion });
  let replies: readonly Record<string, unknown>[];
  try {
    // The pictures of a message that a new conversation goes back to are wanted at once.
    const answer = await (command.type === 'read_image' ? onceUp(put) : put());
    replies = answer.replies;
  } catch {
    return null;
  }
  return replies.flatMap((reply) => {
    const line = JSON.stringify(requestId === undefined ? reply : { ...reply, requestId });
    const message = parseBridgeLine(line);
    return message ? [message] : [];
  });
}

function failureOf(command: BridgeCommand): BridgeMessage | null {
  const type = FAILURES[command.type];
  const requestId = (command as { requestId?: unknown }).requestId;
  if (!type || typeof requestId !== 'string') return null;
  return parseBridgeLine(JSON.stringify({ type, requestId }));
}

/** Where a line goes: the worktree, history and title followers, or the tab's task output. */
function deliver(tabId: string, port: BridgePort, message: BridgeMessage): void {
  switch (message.type) {
    case 'repo_info':
    case 'worktree_list':
    case 'worktree_status':
    case 'worktree_removed':
    case 'worktree_ignored':
    case 'worktree_released':
    case 'worktree_failed':
      receiveWorktree(port, message);
      return;
    case 'session_title':
      receiveSessionTitle(tabId, message);
      return;
    case 'history_list':
    case 'history_chunk':
    case 'history_end':
    case 'history_image_chunk':
    case 'history_image_end':
    case 'session_copied':
    case 'history_failed':
      if (!isTitleAnswer(message)) receiveHistory(tabId, message);
      return;
    case 'event':
      if (message.event.kind === 'task_output') {
        const { task, text, isUnreadable } = message.event;
        changeDaemonChat(tabId, (state) => keepTaskOutput(state, task, isUnreadable ? null : text));
      }
      return;
    default:
      return;
  }
}

async function ask(tabId: string, target: AskTarget, port: BridgePort, command: BridgeCommand) {
  const replies = await repliesTo(target, command);
  const failure = replies === null ? failureOf(command) : null;
  for (const message of replies ?? (failure ? [failure] : [])) deliver(tabId, port, message);
}

const ports = new Map<string, { port: BridgePort; settled: Promise<void>; isDetached: boolean }>();

/**
 * The tab's questions about its repository go out through this, as through the app's own bridge.
 * It asks the conversation the tab showed even once the tab is gone, as a closed tab's worktree
 * is removed through it; `close` lets it go.
 */
export function daemonPort(tabId: string): BridgePort | null {
  const held = ports.get(tabId);
  if (held) return held.port;
  const link = linkOf(tabId);
  if (!link) return null;
  let last = link.chat;
  const target: AskTarget = {
    calls: link.calls,
    chat: () => {
      last = linkOf(tabId)?.chat ?? last;
      return last;
    },
  };
  let release: () => void = () => {};
  const settled = new Promise<void>((resolve) => {
    release = resolve;
  });
  const port: BridgePort = {
    send: (command) => void ask(tabId, target, port, command),
    close: () => {
      if (ports.get(tabId)?.port !== port) return;
      ports.delete(tabId);
      abandonWorktreeRequests(port);
      release();
    },
  };
  ports.set(tabId, { port, settled, isDetached: false });
  return port;
}

/**
 * Hands the tab's port to whoever removes its worktree after the tab is gone: it stays until
 * they close it. Null for a tab with no conversation to ask.
 */
export function detachDaemonPort(tabId: string): BridgePort | null {
  const port = daemonPort(tabId);
  const held = ports.get(tabId);
  if (held) held.isDetached = true;
  return port;
}

/** The tab is gone: its port goes too, unless a removal holds it. */
export function dropDaemonPort(tabId: string): void {
  const held = ports.get(tabId);
  if (held && !held.isDetached) held.port.close();
}

/** Settles once a port handed out for a removal is closed; null when none was handed out. */
export function detachedPortSettled(tabId: string): Promise<void> | null {
  const held = ports.get(tabId);
  return held?.isDetached ? held.settled : null;
}

/** A question for the tab's bridge whose lines its askers wait for: a fire-and-forget `send`. */
export function askOnTab(tabId: string, command: BridgeCommand): void {
  daemonPort(tabId)?.send(command);
}

/** One question whose first line of `types` is the answer; null when none came in `timeoutMs`. */
export async function askFor<M extends BridgeMessage>(
  tabId: string,
  command: BridgeCommand,
  types: readonly M['type'][],
  timeoutMs: number,
): Promise<M | null> {
  const link = linkOf(tabId);
  if (!link) return null;
  const target = { calls: link.calls, chat: () => link.chat };
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), timeoutMs);
  });
  const answered = repliesTo(target, command).then(
    (replies) => (replies?.find((reply) => types.includes(reply.type)) as M | undefined) ?? null,
  );
  const answer = await Promise.race([answered, late]);
  clearTimeout(timer);
  return answer;
}

/**
 * What the subagent did that item `item` started, from the record its agent keeps of it; null
 * where that has nothing of it. Whoever asks hears why it could not be read.
 */
export async function askSubagent(link: DaemonLink, item: string): Promise<BackgroundTask | null> {
  const question: ChatQuestion = { type: 'read_subagent', item };
  const { replies } = await onCurrentChat(link, (chat) => link.calls.ask({ chat, question }));
  const task = replies.find((reply) => reply.type === 'subagent')?.task;
  return isRecord(task) ? toTask(task as unknown as DesktopTask, []) : null;
}
