// What was said in one conversation with Codex, as its history has it: read a page at a time from
// the end, each from where a turn begins, and cut off there for a copy.
import type { ChatItem, ChatItemsPage, ItemBody } from '@/gen/proto';
import { newestCodexItems, olderCodexItems } from './codexPast';
import { orderAt } from './pastItems';
import { NEWEST_PAGE } from './tabPast';

export type CodexRecord = readonly ChatItem[];

const BEFORE = 'hb.';
/** So few that a short conversation has more than one page. */
const TURNS_OF_PAGE = 2;

/** The place of the turn that begins with this item; null where none does. */
export function turnAt({ body }: ChatItem): string | null {
  if (body.kind === 'user') return body.ref ?? null;
  if (body.kind === 'notice' && body.code === 'codex_plan_go_ahead') return body.params.ref ?? null;
  return null;
}

/** The last thing anybody said in it, by its item; none where nobody said a word. */
export function lastSaid(record: CodexRecord): string | undefined {
  return record.findLast(({ body }) => body.kind === 'user' || body.kind === 'assistant')?.id;
}

/** What the person began it with. */
export function firstWords(record: CodexRecord): string {
  for (const { body } of record) if (body.kind === 'user') return body.text;
  return '';
}

export const cursorBefore = ({ id }: ChatItem): string => `${BEFORE}${id}`;

/** The page before `cursor`, an empty one for an item it has no more; null for no cursor of it. */
export function pageBefore(record: CodexRecord, cursor: string): ChatItemsPage | null {
  if (cursor !== NEWEST_PAGE && !cursor.startsWith(BEFORE)) return null;
  const end =
    cursor === NEWEST_PAGE
      ? record.length
      : record.findIndex((item) => cursorBefore(item) === cursor);
  const older = record.slice(0, Math.max(0, end));
  const turns = older.flatMap((item, at) => (turnAt(item) === null ? [] : [at]));
  const items = older.slice(turns.at(-TURNS_OF_PAGE) ?? 0);
  const [first] = items;
  const hasMore = first !== undefined && items.length < older.length;
  return { items, ...(hasMore ? { earlier: cursorBefore(first) } : {}) };
}

/** A record has nothing that is still being written. */
function settled(body: ItemBody): ItemBody {
  if (body.kind !== 'assistant' && body.kind !== 'thinking') return body;
  return body.isStreaming ? { ...body, isStreaming: false } : body;
}

/** What was said in a tab, after what was said before it. */
export function joined(past: CodexRecord, own: CodexRecord): CodexRecord {
  return [...past, ...own].map((item, at) => ({
    ...item,
    order: orderAt(at + 1),
    body: settled(item.body),
  }));
}

/** What the preview's own samples hold, each message with its place. */
export function sampleRecord(): CodexRecord {
  const items = [...olderCodexItems(), ...newestCodexItems()].map(({ body, ...item }) => ({
    ...item,
    body: body.kind === 'user' ? { ...body, ref: crypto.randomUUID() } : body,
  }));
  return joined([], items);
}
