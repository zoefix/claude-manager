// One timeline item as the daemon sent it, read into the generated types. A body of a kind this
// viewer does not know, or of the wrong shape, becomes `unknown` and keeps its `fallback` text.
import type {
  ChatItem,
  DesktopWorktreeBase,
  FileChange,
  ItemBody,
  ToolCall,
  ToolDetail,
} from '@/gen/proto';
import { isRecord } from '../wireValues';
import {
  count,
  list,
  millis,
  num,
  optional,
  type Raw,
  readImages,
  str,
  strings,
  word,
} from './decode';
import { readCard } from './decodeCard';
import {
  cutUtf8,
  MAX_ASSISTANT_ITEM_BYTES,
  MAX_COMMAND_BYTES,
  MAX_THINKING_ITEM_BYTES,
  MAX_TOOL_OUTPUT_BYTES,
  MAX_USER_ITEM_BYTES,
} from './limits';

const UNKNOWN: ItemBody = { kind: 'unknown' };

export function readItem(value: unknown): ChatItem | null {
  if (!isRecord(value)) return null;
  const id = str(value.id);
  const order = count(value.order);
  if (!id || order === undefined) return null;
  return {
    id,
    order,
    at: str(value.at) ?? '',
    ...optional('fallback', str(value.fallback)),
    body: readBody(value.body) ?? UNKNOWN,
  };
}

function text(value: Raw, limit: number): string | null {
  const shown = str(value.text);
  return shown === undefined ? null : cutUtf8(shown, limit);
}

function readBody(value: unknown): ItemBody | null {
  if (!isRecord(value)) return null;
  switch (value.kind) {
    case 'user': {
      const shown = text(value, MAX_USER_ITEM_BYTES);
      if (shown === null) return null;
      return {
        kind: 'user',
        text: shown,
        ...optional('textTotal', count(value.textTotal)),
        images: readImages(value.images),
        fromQueue: value.fromQueue === true,
        ...(value.isAutomatic === true ? { isAutomatic: true } : {}),
        ...(value.isReport === true ? { isReport: true } : {}),
        ...optional('ref', str(value.ref)),
      };
    }
    case 'assistant':
    case 'thinking': {
      const limit = value.kind === 'assistant' ? MAX_ASSISTANT_ITEM_BYTES : MAX_THINKING_ITEM_BYTES;
      const shown = text(value, limit);
      if (shown === null) return null;
      const isStreaming = value.isStreaming === true;
      if (value.kind === 'assistant') {
        return {
          kind: 'assistant',
          text: shown,
          ...optional('textTotal', count(value.textTotal)),
          isStreaming,
        };
      }
      return {
        kind: 'thinking',
        text: shown,
        ...optional('textTotal', count(value.textTotal)),
        isStreaming,
        ...optional('endedAt', time(value.endedAt)),
      };
    }
    case 'tool': {
      const call = readTool(value);
      return call && { kind: 'tool', ...call };
    }
    case 'card': {
      const card = readCard(value);
      return card && { kind: 'card', ...card };
    }
    case 'notice': {
      const code = str(value.code);
      if (!code) return null;
      const params: Record<string, string> = {};
      if (isRecord(value.params)) {
        for (const [key, param] of Object.entries(value.params)) {
          if (typeof param === 'string') params[key] = param;
        }
      }
      return { kind: 'notice', code, params };
    }
    case 'turnEnd':
      return {
        kind: 'turnEnd',
        reason: word(value.reason, ['done', 'error', 'stopped'] as const),
        files: list(value.files, readFileChange) ?? [],
        ...optional('durationMs', count(value.durationMs)),
        ...optional('tokens', readTokens(value.tokens)),
        ...optional('costUsd', num(value.costUsd)),
      };
    case 'command': {
      const shown = text(value, MAX_COMMAND_BYTES);
      return shown === null ? null : { kind: 'command', name: str(value.name) ?? '', text: shown };
    }
    case 'worktree':
      return {
        kind: 'worktree',
        change: word(value.change, ['created', 'opened', 'entered', 'left'] as const),
        name: str(value.name) ?? '',
        ...optional('branch', str(value.branch)),
        ...optional('base', worktreeBase(value.base)),
        ...optional('defaultBranch', str(value.defaultBranch)),
      };
    case 'taskResult':
      return {
        kind: 'taskResult',
        task: str(value.task) ?? '',
        title: str(value.title) ?? '',
        state: word(value.state, ['done', 'failed', 'stopped'] as const),
        summary: str(value.summary) ?? '',
      };
    default:
      return null;
  }
}

function readFileChange(value: unknown): FileChange | null {
  if (!isRecord(value)) return null;
  const path = str(value.path);
  return path === undefined
    ? null
    : {
        path,
        added: count(value.added) ?? 0,
        removed: count(value.removed) ?? 0,
        isCreated: value.isCreated === true,
      };
}

function readTokens(value: unknown) {
  if (!isRecord(value)) return undefined;
  return {
    input: count(value.input) ?? 0,
    output: count(value.output) ?? 0,
    cacheRead: count(value.cacheRead) ?? 0,
    cacheWrite: count(value.cacheWrite) ?? 0,
  };
}

const CATEGORIES = [
  'read',
  'edit',
  'create',
  'command',
  'search',
  'web',
  'agent',
  'other',
] as const;
const TOOL_STATES = ['running', 'done', 'error', 'stopped'] as const;

function readTool(value: Raw): ToolCall | null {
  const call = str(value.call);
  const name = str(value.name);
  if (!call || name === undefined) return null;
  const output = str(value.output);
  return {
    call,
    name,
    category: word(value.category, CATEGORIES),
    group: str(value.group) ?? call,
    ...optional('target', str(value.target)),
    state: word(value.state, TOOL_STATES),
    isBlocked: value.isBlocked === true,
    ...(value.isRefused === true ? { isRefused: true } : {}),
    ...optional('fileChange', readFileChange(value.fileChange) ?? undefined),
    ...optional('input', value.input),
    ...optional(
      'output',
      output === undefined ? undefined : cutUtf8(output, MAX_TOOL_OUTPUT_BYTES),
    ),
    ...optional('outputTotal', count(value.outputTotal)),
    ...optional('detail', readDetail(value.detail)),
    ...optional('endedAt', time(value.endedAt)),
  };
}

/** A time the daemon gave, when it reads as one. */
function time(value: unknown): string | undefined {
  return millis(value) === null ? undefined : str(value);
}

function worktreeBase(value: unknown): DesktopWorktreeBase | undefined {
  return value === 'fresh' || value === 'head' ? value : undefined;
}

function readDetail(value: unknown): ToolDetail | undefined {
  if (!isRecord(value)) return undefined;
  switch (value.kind) {
    case 'bash':
      return {
        kind: 'bash',
        stdout: str(value.stdout) ?? '',
        stderr: str(value.stderr) ?? '',
        isInterrupted: value.isInterrupted === true,
        note: str(value.note) ?? '',
        cutChars: count(value.cutChars) ?? 0,
      };
    case 'patch':
      return {
        kind: 'patch',
        path: str(value.path) ?? '',
        hunks:
          list(value.hunks, (hunk) =>
            isRecord(hunk)
              ? {
                  oldStart: count(hunk.oldStart) ?? 0,
                  oldLines: count(hunk.oldLines) ?? 0,
                  newStart: count(hunk.newStart) ?? 0,
                  newLines: count(hunk.newLines) ?? 0,
                  lines: strings(hunk.lines),
                }
              : null,
          ) ?? [],
        isNewFile: value.isNewFile === true,
        cutLines: count(value.cutLines) ?? 0,
      };
    case 'sources':
      return {
        kind: 'sources',
        query: str(value.query) ?? '',
        sources:
          list(value.sources, (source) =>
            isRecord(source)
              ? { title: str(source.title) ?? '', url: str(source.url) ?? '' }
              : null,
          ) ?? [],
      };
    case 'fetch':
      return {
        kind: 'fetch',
        url: str(value.url) ?? '',
        ...optional('code', count(value.code)),
        ...optional('bytes', count(value.bytes)),
      };
    case 'image':
      return {
        kind: 'image',
        mediaType: word(value.mediaType, ['image/png', 'image/jpeg', 'image/gif', 'image/webp']),
        ...optional('data', str(value.data)),
        ...optional('bytes', count(value.bytes)),
      };
    case 'agent':
      return {
        kind: 'agent',
        model: str(value.model) ?? '',
        ...optional('effort', str(value.effort)),
      };
    default:
      return { kind: 'unknown' };
  }
}
