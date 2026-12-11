// A task's transcript, as the daemon numbers it, read into the chat's own items: the helper's
// words, thinking and calls look just as they do in a conversation of this app. What the chat
// has no item for (messages to and from the helper, a program's output, subagents) becomes rows of
// its own.
import type { ChatItem, ToolChild, ToolItem } from '@/features/claudeChat/chatModel';
import type { OwnRow, Row } from '@/features/claudeChat/transcript/rows';
import type {
  TeamDeliveryState,
  TeamImage,
  TeamJobEvent,
  TeamJobItem,
  TeamOutputStream,
  TeamSpeaker,
  TeamTodo,
} from '@/ipc/types';

const MAX_TEXT_CHARS = 2 * 1024 * 1024;
const EDIT_TOOLS: ReadonlySet<string> = new Set(['Edit', 'Write', 'MultiEdit', 'NotebookEdit']);
const SUBAGENT_TOOLS: ReadonlySet<string> = new Set(['Task', 'Agent']);

export type DeliveryState = 'pending' | TeamDeliveryState;

export interface Delivery {
  state: DeliveryState;
  reason: string | null;
}

export interface OutputChunk {
  stream: TeamOutputStream;
  text: string;
}

export type FileChangeKind = 'add' | 'delete' | 'update';

export interface FileChange {
  path: string;
  kind: FileChangeKind;
}

export type SubagentStep =
  | { kind: 'call'; call: ToolChild }
  | { kind: 'text'; id: string; text: string }
  | { kind: 'thinking'; id: string; text: string };

export type LiveOwn =
  | {
      kind: 'message';
      from: TeamSpeaker;
      text: string;
      images: readonly TeamImage[];
      /** How far a message from the person got; null for one that is not followed. */
      delivery: Delivery | null;
    }
  | { kind: 'run'; run: number; model: string | null }
  | { kind: 'output'; chunks: readonly OutputChunk[] }
  | { kind: 'notice'; text: string; isError: boolean }
  /** A turn that ended in an error, in the helper's words when it gave any. */
  | { kind: 'failed'; text: string }
  | { kind: 'subagent'; call: ToolChild; steps: readonly SubagentStep[] }
  /** Codex's file changes: which files, and no text of the change. */
  | { kind: 'files'; call: ToolChild; files: readonly FileChange[] };

export interface LiveRow extends OwnRow {
  live: LiveOwn;
}

export function isLiveRow(row: Row): row is LiveRow {
  return row.kind === 'own' && 'live' in row;
}

export type Entry = ChatItem | LiveRow;

export interface LiveItems {
  entries: readonly Entry[];
  /** The task list the turn going on wrote; none until it writes one, nor once it finished. */
  todos: readonly TeamTodo[];
  /** When the latest run started; null before any. */
  runStartedAt: number | null;
}

type ItemOf<K extends TeamJobItem['kind']> = Extract<TeamJobItem, { kind: K }>;
type Thinking = Extract<ChatItem, { kind: 'thinking' }>;
type Assistant = Extract<ChatItem, { kind: 'assistant' }>;
type MessageOwn = Extract<LiveOwn, { kind: 'message' }>;

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function text(value: unknown): string | null {
  return typeof value === 'string' && value.trim() !== '' ? value : null;
}

function changeKind(value: unknown): FileChangeKind {
  if (value === 'add' || value === 'create' || value === 'created') return 'add';
  if (value === 'delete' || value === 'remove' || value === 'deleted') return 'delete';
  return 'update';
}

/** Codex's file change: `Edit` with the files it touched and none of their text. */
export function codexChanges(name: string, input: unknown): FileChange[] | null {
  const fields = record(input);
  if (name !== 'Edit' || !fields || typeof fields.old_string === 'string') return null;
  if (!Array.isArray(fields.changes)) return null;
  const files = fields.changes.flatMap((change): FileChange[] => {
    const path = text(record(change)?.path);
    return path ? [{ path, kind: changeKind(record(change)?.kind) }] : [];
  });
  const single = text(fields.file_path);
  return files.length > 0 || !single ? files : [{ path: single, kind: 'update' }];
}

/** Two passages that say the same, line breaks and outer spaces aside. */
function sameWords(said: string, again: string): boolean {
  const squeeze = (value: string) => value.replace(/\s+/g, ' ').trim();
  const before = squeeze(said);
  const after = squeeze(again);
  return before === after || (after.length >= 40 && before.includes(after));
}

/** Walks the events once, oldest first; each kind of item has its own step. */
class Walk {
  readonly entries: Entry[] = [];
  todos: readonly TeamTodo[] = [];
  runStartedAt: number | null = null;
  private run = 0;
  /** Where the turn going on began: after the latest message or summary. */
  private turnStart = 0;
  /** The latest call by the id its program gave it; a later run may use an id again. */
  private readonly calls = new Map<string, ToolChild>();
  private readonly open = new Set<ToolChild>();
  private readonly subagents = new Map<string, SubagentStep[]>();
  private readonly messages = new Map<string, MessageOwn>();
  /** What the latest entry can still take more of. */
  private tail:
    | { kind: 'text'; group: string; item: Assistant }
    | { kind: 'thinking'; item: Thinking }
    | { kind: 'output'; chunks: OutputChunk[] }
    | null = null;

  add(event: TeamJobEvent): void {
    const { item } = event;
    const at = Date.parse(event.at);
    switch (item.kind) {
      case 'started':
        this.settle();
        this.run += 1;
        this.runStartedAt = Number.isNaN(at) ? null : at;
        this.todos = [];
        this.push(this.own(event, { kind: 'run', run: this.run, model: item.model ?? null }));
        return;
      case 'message':
        this.message(event, item);
        return;
      case 'delivery': {
        const message = this.messages.get(item.id);
        if (message) message.delivery = { state: item.state, reason: item.reason ?? null };
        return;
      }
      case 'text':
        if (item.parent !== undefined) this.subagentText(event, item.parent, item);
        else this.text(event, item);
        return;
      case 'thinking':
        if (item.parent !== undefined) this.subagentThinking(event, item.parent, item.text);
        else this.thinking(event, item.text, at);
        return;
      case 'tool':
        this.tool(event, item, at);
        return;
      case 'toolResult': {
        const call = this.calls.get(item.id);
        if (call?.state !== 'running') return;
        call.state = item.isError ? 'error' : 'done';
        call.output = item.output;
        if (!Number.isNaN(at)) call.endedAt = at;
        this.open.delete(call);
        return;
      }
      case 'todos':
        this.todos = item.items;
        return;
      case 'output':
        if (this.tail?.kind === 'output') this.tail.chunks.push(item);
        else {
          const chunks: OutputChunk[] = [item];
          this.push(this.own(event, { kind: 'output', chunks }));
          this.tail = { kind: 'output', chunks };
        }
        return;
      case 'notice':
        this.push(this.own(event, { kind: 'notice', text: item.text, isError: item.isError }));
        return;
      case 'finished':
        this.finished(event, item);
        this.todos = [];
        return;
    }
  }

  /** Nothing still under way gets an answer now: its run is over. */
  settle(): void {
    for (const call of this.open) call.state = 'stopped';
    this.open.clear();
  }

  private push(entry: Entry): void {
    this.entries.push(entry);
    this.tail = null;
  }

  private own(event: TeamJobEvent, live: LiveOwn, isPrompt = false): LiveRow {
    return { kind: 'own', id: `live-${event.seq}`, live, ...(isPrompt ? { isPrompt } : {}) };
  }

  private message(event: TeamJobEvent, item: ItemOf<'message'>): void {
    const message: MessageOwn = {
      kind: 'message',
      from: item.from,
      text: item.text,
      images: item.images,
      // Only the person's own messages are followed until they arrive.
      delivery:
        item.id !== undefined && item.from === 'user' ? { state: 'pending', reason: null } : null,
    };
    if (item.id !== undefined) this.messages.set(item.id, message);
    // The helper writing to the main account is part of its turn, not a new prompt.
    if (item.from === 'helper') {
      this.push(this.own(event, message));
      return;
    }
    this.push(this.own(event, message, true));
    this.turnStart = this.entries.length;
  }

  private text(event: TeamJobEvent, item: ItemOf<'text'>): void {
    const { tail } = this;
    if (tail?.kind === 'text' && item.group !== undefined && tail.group === item.group) {
      tail.item.text = `${tail.item.text}${item.text}`.slice(0, MAX_TEXT_CHARS);
      return;
    }
    const entry: Assistant = { kind: 'assistant', id: `live-${event.seq}`, text: item.text };
    this.push(entry);
    if (item.group !== undefined) this.tail = { kind: 'text', group: item.group, item: entry };
  }

  private thinking(event: TeamJobEvent, words: string, at: number): void {
    const when = Number.isNaN(at) ? 0 : at;
    if (this.tail?.kind === 'thinking') {
      const { item } = this.tail;
      item.text = `${item.text}${words}`.slice(0, MAX_TEXT_CHARS);
      item.endedAt = when;
      return;
    }
    const entry: Thinking = {
      kind: 'thinking',
      id: `live-${event.seq}`,
      text: words,
      startedAt: when,
      endedAt: when,
    };
    this.push(entry);
    this.tail = { kind: 'thinking', item: entry };
  }

  private tool(event: TeamJobEvent, item: ItemOf<'tool'>, at: number): void {
    let call: ToolChild = {
      id: `live-${event.seq}`,
      tool: item.name,
      input: item.input,
      state: 'running',
      output: '',
      ...(Number.isNaN(at) ? {} : { startedAt: at }),
    };
    const files = codexChanges(item.name, item.input);
    if (item.parent !== undefined) {
      this.stepsOf(event, item.parent).push({ kind: 'call', call });
    } else if (SUBAGENT_TOOLS.has(item.name)) {
      const steps: SubagentStep[] = [];
      this.subagents.set(item.id, steps);
      this.push(this.own(event, { kind: 'subagent', call, steps }));
    } else if (files) {
      this.push(this.own(event, { kind: 'files', call, files }));
    } else {
      const entry: ToolItem = { ...call, kind: 'tool' };
      this.push(entry);
      call = entry;
    }
    // Its result settles the very object that is drawn.
    this.calls.set(item.id, call);
    this.open.add(call);
  }

  /** A subagent's steps; one whose call is not held (it came before what was read) gets a row. */
  private stepsOf(event: TeamJobEvent, parent: string): SubagentStep[] {
    const known = this.subagents.get(parent);
    if (known) return known;
    const steps: SubagentStep[] = [];
    this.subagents.set(parent, steps);
    const call: ToolChild = {
      id: `live-${event.seq}-agent`,
      tool: 'Agent',
      input: {},
      state: 'running',
      output: '',
    };
    this.calls.set(parent, call);
    this.open.add(call);
    this.push(this.own(event, { kind: 'subagent', call, steps }));
    return steps;
  }

  private subagentText(event: TeamJobEvent, parent: string, item: ItemOf<'text'>): void {
    const steps = this.stepsOf(event, parent);
    const last = steps[steps.length - 1];
    if (last?.kind === 'text' && item.group !== undefined && last.id === `group-${item.group}`) {
      last.text = `${last.text}${item.text}`.slice(0, MAX_TEXT_CHARS);
      return;
    }
    const id = item.group !== undefined ? `group-${item.group}` : `live-${event.seq}`;
    steps.push({ kind: 'text', id, text: item.text });
  }

  private subagentThinking(event: TeamJobEvent, parent: string, words: string): void {
    const steps = this.stepsOf(event, parent);
    const last = steps[steps.length - 1];
    if (last?.kind === 'thinking') last.text = `${last.text}${words}`.slice(0, MAX_TEXT_CHARS);
    else steps.push({ kind: 'thinking', id: `live-${event.seq}`, text: words });
  }

  private finished(event: TeamJobEvent, item: ItemOf<'finished'>): void {
    this.settle();
    const words = item.text.trim();
    const turn = this.entries.slice(this.turnStart);
    if (item.isError) {
      this.push(this.own(event, { kind: 'failed', text: words }));
    } else if (
      words !== '' &&
      !turn.some((entry) => entry.kind === 'assistant' && sameWords(entry.text, words))
    ) {
      this.push({ kind: 'assistant', id: `live-${event.seq}-report`, text: item.text });
    }
    const tokens =
      item.outputTokens !== undefined
        ? { input: item.inputTokens ?? 0, output: item.outputTokens, cacheRead: 0, cacheWrite: 0 }
        : null;
    this.push({
      kind: 'turn_summary',
      id: `live-${event.seq}`,
      files: changedPaths(turn).size,
      durationMs: item.durationMs ?? null,
      tokens,
      costUsd: null,
    });
    this.turnStart = this.entries.length;
  }
}

function editedPath(call: ToolChild): string | null {
  if (!EDIT_TOOLS.has(call.tool) || call.state !== 'done') return null;
  const fields = record(call.input);
  return text(fields?.file_path) ?? text(fields?.notebook_path);
}

/** Distinct files the turn's finished, error-free edits wrote to, its subagents' included. */
export function changedPaths(entries: readonly Entry[]): Set<string> {
  const paths = new Set<string>();
  const add = (path: string | null) => {
    if (path) paths.add(path);
  };
  for (const entry of entries) {
    if (entry.kind === 'tool') add(editedPath(entry));
    if (entry.kind !== 'own') continue;
    const { live } = entry;
    if (live.kind === 'files' && live.call.state === 'done') {
      for (const file of live.files) add(file.path);
    } else if (live.kind === 'subagent') {
      for (const step of live.steps) if (step.kind === 'call') add(editedPath(step.call));
    }
  }
  return paths;
}

/**
 * The transcript as entries in order. While the task runs, what has no end yet is under way;
 * once it stopped, nothing more will come back for it.
 */
export function readTranscript(events: readonly TeamJobEvent[], isRunning: boolean): LiveItems {
  const walk = new Walk();
  for (const event of events) walk.add(event);
  if (!isRunning) walk.settle();
  return { entries: walk.entries, todos: walk.todos, runStartedAt: walk.runStartedAt };
}
