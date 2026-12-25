// What find in the conversation searches: the words of each drawn row, folded parts included, and
// where the query occurs in them. Pure; the find bar and its marks are drawn elsewhere.
import { splitAttachedFiles } from '../attachmentNote';
import type { ChatItem, NoticeCode } from '../chatModel';
import { isReport, reportWords } from '../subSession/reportParts';
import type { ToolDetail } from '../toolDetail';
import { NOT_KEPT } from '../viewer/attachmentsNotKept';
import { notSentKey } from '../viewer/notSent';

/** One per drawn item, its searchable words joined by line breaks. */
export interface FindTarget {
  itemId: string;
  text: string;
}

/** The `index`-th occurrence (from 0) of the query in that item's text. */
export interface FindMatch {
  itemId: string;
  index: number;
}

export const MAX_FIND_MATCHES = 2000;

const MAX_TARGET_CHARS = 256 * 1024;
const MAX_QUERY_CHARS = 200;
const MAX_INPUT_STRINGS = 200;
const MAX_INPUT_DEPTH = 6;

/** Items are never changed in place, so a row's words are worked out once. */
const targetCache = new WeakMap<ChatItem, FindTarget | null>();
const lowerCache = new WeakMap<FindTarget, string>();

/** Every string value of a tool's input, in order, keys left out. */
function inputStrings(value: unknown, into: string[] = [], depth = 0): string[] {
  if (into.length >= MAX_INPUT_STRINGS || depth > MAX_INPUT_DEPTH) return into;
  if (typeof value === 'string') {
    if (value !== '') into.push(value);
  } else if (Array.isArray(value)) {
    for (const entry of value) inputStrings(entry, into, depth + 1);
  } else if (typeof value === 'object' && value !== null) {
    for (const entry of Object.values(value)) inputStrings(entry, into, depth + 1);
  }
  return into;
}

function detailStrings(detail: ToolDetail | undefined): string[] {
  switch (detail?.kind) {
    case 'bash':
      return [detail.stdout, detail.stderr, detail.note];
    case 'patch':
      return [detail.path, ...detail.hunks.flatMap((hunk) => hunk.lines)];
    case 'sources':
      return [detail.query, ...detail.sources.flatMap((source) => [source.title, source.url])];
    case 'fetch':
      return [detail.url];
    default:
      return [];
  }
}

/** Notices drawn with their `detail` as it is; that of any other is a code, or not drawn at all. */
const SHOWS_DETAIL: ReadonlySet<NoticeCode> = new Set([
  'turn_error',
  'submit_failed',
  'image_failed',
  'file_failed',
  'disk_full',
  'message_too_long',
  'model_reread',
  'effort_reread',
  'codex_warning',
]);

function noticeWords({ code, detail }: { code: NoticeCode; detail: string }): string[] {
  // These two have codes of this window's own among the words of the engine.
  const isCode = detail === NOT_KEPT || notSentKey(detail) !== null;
  return SHOWS_DETAIL.has(code) && !isCode ? [detail] : [];
}

function wordsOf(item: ChatItem): string[] | null {
  switch (item.kind) {
    case 'user': {
      if (item.isReport || isReport(item.text)) return reportWords(item.text);
      // As drawn: the names of its files, then its words.
      const { words, files } = splitAttachedFiles(item.text);
      return [...files.map((file) => file.name), words];
    }
    case 'assistant':
    case 'thinking':
      return [item.text];
    case 'command':
      return [`/${item.name}`, item.text];
    case 'tool':
      return [...inputStrings(item.input), item.output, ...detailStrings(item.detail)];
    case 'request':
      // A card still waiting is not part of the conversation yet.
      return item.state === 'pending'
        ? null
        : [item.summary, ...inputStrings(item.input), item.settled?.reason ?? ''];
    case 'notice':
      return noticeWords(item);
    case 'task_result':
      return [item.title];
    case 'worktree':
      return [item.name, item.branch ?? '', item.defaultBranch ?? ''];
    case 'turn_summary':
      return null;
  }
}

function targetOf(item: ChatItem): FindTarget | null {
  const cached = targetCache.get(item);
  if (cached !== undefined) return cached;
  const words = wordsOf(item)?.filter((word) => word !== '');
  const target =
    words && words.length > 0
      ? { itemId: item.id, text: words.join('\n').slice(0, MAX_TARGET_CHARS) }
      : null;
  targetCache.set(item, target);
  return target;
}

/** The searchable words of each item, in conversation order; the caller passes drawn items only. */
export function findTargets(items: readonly ChatItem[]): readonly FindTarget[] {
  return items.flatMap((item) => targetOf(item) ?? []);
}

function lowered(target: FindTarget): string {
  let text = lowerCache.get(target);
  if (text === undefined) {
    text = target.text.toLowerCase();
    lowerCache.set(target, text);
  }
  return text;
}

/**
 * Literal, case-insensitive, non-overlapping matches, left to right, at most 2000. A query of
 * whitespace only matches nothing.
 */
export function findMatches(
  targets: readonly FindTarget[],
  query: string,
): { matches: readonly FindMatch[]; isCapped: boolean } {
  const needle = query.slice(0, MAX_QUERY_CHARS).toLowerCase();
  if (needle.trim() === '') return { matches: [], isCapped: false };
  const matches: FindMatch[] = [];
  for (const target of targets) {
    const text = lowered(target);
    let index = 0;
    for (let at = text.indexOf(needle); at >= 0; at = text.indexOf(needle, at + needle.length)) {
      if (matches.length === MAX_FIND_MATCHES) return { matches, isCapped: true };
      matches.push({ itemId: target.itemId, index });
      index += 1;
    }
  }
  return { matches, isCapped: false };
}
