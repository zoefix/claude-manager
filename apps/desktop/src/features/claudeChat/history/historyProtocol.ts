// What the bridge answers about past sessions (guest/claude-gui/history.py), in its own words or
// in those the daemon passes them on with. Like every other line from Linux it is untrusted:
// checked and bounded here, and only ever drawn as text.
import { withoutAttachmentNote } from '../attachmentNote';
import type { ChatItem, SavedImages } from '../chatModel';
import type { AgentRun } from '../tasks/taskModel';
import { isRecord, name, number, text } from '../wireValues';
import { worktreeMoveOf } from '../worktree/worktreeModel';

const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const MAX_TITLE_CHARS = 200;
const MAX_SUMMARY_CHARS = 2000;
const MAX_SESSIONS = 200;
const MAX_CHUNK_ITEMS = 2000;
const MAX_OUTPUT_CHARS = 16 * 1024;
const MAX_IMAGES = 100;
const MAX_IMAGE_SIDE = 65_535;
const MAX_IMAGE_CHUNK_CHARS = 1024 * 1024;
const IMAGE_TYPES: ReadonlySet<string> = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
]);

export interface SessionSummary {
  id: string;
  /** Empty while nothing names it, as after a first message of only a picture. */
  title: string;
  /** The first thing the person wrote, for finding a session by more than its title. */
  prompt: string;
  updatedAt: number;
  /** It only ever ran headless (`claude -p`, a script or a task handed out). */
  isHeadless?: boolean;
}

type ImageSizes = NonNullable<SavedImages['sizes']>;

export type HistoryItem =
  | { k: 'user'; text: string; images: number; ref: string | null; sizes?: ImageSizes }
  | { k: 'text'; text: string }
  | { k: 'thinking'; text: string }
  | {
      k: 'tool';
      id: string;
      name: string;
      input: unknown;
      isError: boolean;
      output: string;
      /** No result was saved: the session ended before the call did. */
      isOpen: boolean;
      /** The background task it started has reported how that went. */
      ended: { status: string; summary: string } | null;
      /** What the subagent it started last ran on, when its own session file says. */
      agentRun: AgentRun | null;
    }
  | { k: 'stopped' };

export type HistoryMessage =
  | {
      type: 'history_list';
      requestId: string;
      sessions: readonly SessionSummary[];
      isPartial: boolean;
    }
  | { type: 'history_chunk'; requestId: string; items: readonly HistoryItem[] }
  | { type: 'history_end'; requestId: string; chunks: number; isPartial: boolean }
  | { type: 'history_image_chunk'; requestId: string; data: string }
  | { type: 'history_image_end'; requestId: string; chunks: number; mediaType: string }
  /** A new session from part of an old one; no id when nothing came before the prompt. */
  | { type: 'session_copied'; requestId: string; id: string | null; prompt: string; images: number }
  /** The title Claude Code keeps in a session's file; null while it keeps none. */
  | {
      type: 'session_title';
      requestId: string;
      id: string;
      title: string | null;
      isCustom: boolean;
    }
  | { type: 'history_failed'; requestId: string };

/** The one thing from Linux that reaches a command line, so nothing but an id gets through. */
export function parseSessionId(value: unknown): string | null {
  return typeof value === 'string' && SESSION_ID.test(value) ? value : null;
}

function parseSession(raw: unknown): SessionSummary | null {
  if (!isRecord(raw)) return null;
  const id = parseSessionId(raw.id);
  const title = text(raw.title, MAX_TITLE_CHARS);
  const updatedAt = number(raw.updatedAt);
  if (id === null || title === null || updatedAt === null) return null;
  return {
    id,
    title,
    prompt: text(raw.prompt, MAX_TITLE_CHARS) ?? '',
    updatedAt,
    ...(raw.isHeadless === true || raw.headless === true ? { isHeadless: true } : {}),
  };
}

function parseEnded(raw: unknown): { status: string; summary: string } | null {
  if (!isRecord(raw)) return null;
  const status = name(raw.status);
  return status === null ? null : { status, summary: text(raw.summary, MAX_SUMMARY_CHARS) ?? '' };
}

function parseAgentRun(raw: Record<string, unknown>): AgentRun | null {
  const run = isRecord(raw.agentRun)
    ? raw.agentRun
    : { model: raw.agentModel, effort: raw.agentEffort };
  const model = name(run.model);
  return model === null ? null : { model, effort: name(run.effort) };
}

function isSide(value: unknown): value is number {
  return Number.isInteger(value) && Number(value) > 0 && Number(value) <= MAX_IMAGE_SIDE;
}

function parseSize(raw: unknown): ImageSizes[number] {
  if (!Array.isArray(raw) || raw.length !== 2) return null;
  const [width, height] = raw;
  return isSide(width) && isSide(height) ? { width, height } : null;
}

/** One for each of `count` images, or none: which is whose goes by their order alone. */
function parseSizes(raw: unknown, count: number): ImageSizes | null {
  if (!Array.isArray(raw) || raw.length !== count) return null;
  const sizes = raw.map(parseSize);
  return sizes.some(present) ? sizes : null;
}

function parseItem(raw: unknown): HistoryItem | null {
  if (!isRecord(raw)) return null;
  switch (raw.k) {
    case 'user': {
      const images = Math.min(MAX_IMAGES, Math.max(0, Math.floor(number(raw.images) ?? 0)));
      const sizes = parseSizes(raw.sizes, images);
      return {
        k: 'user',
        text: text(raw.text) ?? '',
        images,
        ref: parseSessionId(raw.ref),
        ...(sizes ? { sizes } : {}),
      };
    }
    case 'text': {
      const value = text(raw.text);
      return value ? { k: 'text', text: value } : null;
    }
    case 'thinking': {
      const value = text(raw.text);
      return value ? { k: 'thinking', text: value } : null;
    }
    case 'tool': {
      const id = name(raw.id);
      const tool = name(raw.name);
      if (id === null || tool === null) return null;
      return {
        k: 'tool',
        id,
        name: tool,
        input: raw.input,
        isError: raw.isError === true,
        output: text(raw.output, MAX_OUTPUT_CHARS) ?? '',
        isOpen: raw.isOpen === true,
        ended: parseEnded(raw.ended),
        agentRun: parseAgentRun(raw),
      };
    }
    case 'stopped':
      return { k: 'stopped' };
    default:
      return null;
  }
}

function present<T>(value: T | null): value is T {
  return value !== null;
}

export function parseHistoryMessage(raw: Record<string, unknown>): HistoryMessage | null {
  const requestId = name(raw.requestId);
  if (requestId === null) return null;
  switch (raw.type) {
    case 'history_list':
      return Array.isArray(raw.sessions)
        ? {
            type: 'history_list',
            requestId,
            sessions: raw.sessions.slice(0, MAX_SESSIONS).map(parseSession).filter(present),
            isPartial: raw.isPartial === true,
          }
        : null;
    case 'history_chunk':
      return Array.isArray(raw.items)
        ? {
            type: 'history_chunk',
            requestId,
            items: raw.items.slice(0, MAX_CHUNK_ITEMS).map(parseItem).filter(present),
          }
        : null;
    case 'history_end':
      return {
        type: 'history_end',
        requestId,
        chunks: number(raw.chunks) ?? 0,
        isPartial: raw.isPartial === true,
      };
    case 'history_image_chunk': {
      // Never cut short like other text: half an image would still draw, as a broken one.
      const data = raw.data;
      return typeof data === 'string' && data.length <= MAX_IMAGE_CHUNK_CHARS
        ? { type: 'history_image_chunk', requestId, data }
        : { type: 'history_failed', requestId };
    }
    case 'history_image_end': {
      // Only image kinds a browser draws without running anything, which leaves out SVG.
      const mediaType = name(raw.mediaType);
      return mediaType === null || !IMAGE_TYPES.has(mediaType)
        ? { type: 'history_failed', requestId }
        : { type: 'history_image_end', requestId, chunks: number(raw.chunks) ?? 0, mediaType };
    }
    case 'session_copied': {
      const id = parseSessionId(raw.id);
      // Anything but a session id or a plain null is not to be resumed.
      if (id === null && raw.id !== null) return { type: 'history_failed', requestId };
      const images = number(raw.images) ?? 0;
      return {
        type: 'session_copied',
        requestId,
        id,
        // It goes into the box, where the note does not belong.
        prompt: withoutAttachmentNote(text(raw.prompt) ?? ''),
        images: Math.min(MAX_IMAGES, Math.max(0, Math.floor(images))),
      };
    }
    case 'session_title': {
      const id = parseSessionId(raw.id);
      if (id === null) return { type: 'history_failed', requestId };
      const title = text(raw.title, MAX_TITLE_CHARS)?.replace(/\s+/g, ' ').trim() || null;
      return { type: 'session_title', requestId, id, title, isCustom: raw.isCustom === true };
    }
    case 'history_failed':
      return { type: 'history_failed', requestId };
    default:
      return null;
  }
}

/** Claude's own move into or out of a worktree, as the quiet row a live session shows for it. */
function worktreeItem(item: Extract<HistoryItem, { k: 'tool' }>, id: string): ChatItem | null {
  if (item.isOpen || item.isError) return null;
  const move = worktreeMoveOf(item.name, item.input, null, null);
  return move && { kind: 'worktree', id, ...move, base: null, defaultBranch: null };
}

function chatItem(item: HistoryItem, id: string, session: string): ChatItem {
  switch (item.k) {
    case 'user':
      return {
        kind: 'user',
        id,
        text: withoutAttachmentNote(item.text),
        images: [],
        ...(item.ref ? { ref: item.ref } : {}),
        ...(item.images > 0 && item.ref
          ? {
              savedImages: {
                session,
                ref: item.ref,
                count: item.images,
                ...(item.sizes ? { sizes: item.sizes } : {}),
              },
            }
          : {}),
      };
    case 'text':
      return { kind: 'assistant', id, text: item.text };
    case 'thinking':
      return { kind: 'thinking', id, text: item.text, startedAt: 0, endedAt: 0 };
    case 'tool':
      return (
        worktreeItem(item, id) ?? {
          kind: 'tool',
          id,
          tool: item.name,
          input: item.input,
          state: item.isOpen ? 'stopped' : item.isError ? 'error' : 'done',
          output: item.output,
          ...(item.ended ? { ended: item.ended } : {}),
          ...(item.agentRun ? { agentRun: item.agentRun } : {}),
        }
      );
    case 'stopped':
      return { kind: 'notice', id, code: 'turn_stopped', detail: '' };
  }
}

/** A saved session as the conversation's rows. The ids stay clear of those a live turn hands out. */
export function historyChatItems(items: readonly HistoryItem[], session: string): ChatItem[] {
  return items.map((item, index) => chatItem(item, `history-${index}`, session));
}
