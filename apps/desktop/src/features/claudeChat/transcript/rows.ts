import type { ChatItem, ToolItem } from '../chatModel';
import { crewToolOf, isCrewCard } from '../crew/crewTools';
import { startedJob } from '../runs/callKinds';
import { shellOf } from '../runs/commandWords';
import type { JobNames, ToolEntry } from '../runs/stretches';
import { isQuietTool } from '../toolSummary';
import type { TurnSummaryItem } from '../turnSummary';
import { movedCallsOf } from './movedCalls';
import { isResumedMark, keepLastResumed } from './resumedMarks';

type ThinkingItem = Extract<ChatItem, { kind: 'thinking' }>;

export type GroupRow = {
  kind: 'tools';
  id: string;
  entries: readonly ToolEntry[];
  tools: readonly ToolItem[];
  /** Background commands it asks after that rows before it started, by name. */
  jobs?: JobNames;
};
/** Calls whose work lives in the tasks panel: one line here, side by side ones sharing it. */
export type TasksRow = { kind: 'tasks'; id: string; tools: readonly ToolItem[] };
/** 駕駛員's crew call as its own card; its smaller ones are among the tool calls. */
export type CrewCardRow = { kind: 'crewCard'; id: string; tool: ToolItem };
/**
 * A row of a transcript drawn with the chat's rows but not made of the chat's items, such as a
 * helper's work followed live: the chat places it, and the frame's `renderRow` draws it.
 */
export interface OwnRow {
  kind: 'own';
  id: string;
  /** It opens a turn, as a prompt does. */
  isPrompt?: boolean;
}
export type Row = ChatItem | GroupRow | TasksRow | CrewCardRow | OwnRow;

/** The words a turn answers: the person's prompt, or a row of another view that stands for one. */
function isPrompt(row: Row): boolean {
  return row.kind === 'user' || (row.kind === 'own' && row.isPrompt === true);
}

function leavesNoRow(item: ChatItem): boolean {
  if (item.kind === 'tool') return isQuietTool(item.tool);
  // A model may think without saying what: its block comes with a signature and no text.
  if (item.kind === 'thinking') return item.text.trim() === '';
  if (item.kind !== 'request') return false;
  // A waiting question lives above the box.
  if (item.state === 'pending' || item.state === 'cancelled') return true;
  // A start card that went with its session has nothing to say.
  if (item.request === 'session') return item.state === 'moved';
  // A plain yes has nothing left to say, unless the organization's rules did not let it stand or
  // the yes is remembered beyond this call.
  if (item.request !== 'permission' || item.state === 'moved' || item.settled) return false;
  return !(item.state === 'allowed' && item.summary);
}

/** The person's yes to a plan of Codex's, where the plan's own row above it says as much. */
function isSaidByPlan(item: ChatItem, before: ChatItem | undefined): boolean {
  if (item.kind !== 'notice' || item.code !== 'codex_plan_go_ahead') return false;
  return before?.kind === 'request' && before.request === 'plan' && before.state === 'allowed';
}

type OpenGroup = GroupRow & { entries: ToolEntry[]; tools: ToolItem[]; jobs?: Map<string, string> };

/** Adds a call to its row, with the name of the background command it asks after, if that is known. */
function addCall(row: OpenGroup, item: ToolItem, started: Map<string, string>): void {
  row.entries.push(item);
  row.tools.push(item);
  const own = startedJob(item);
  if (own) started.set(own, shellOf(item).name);
  const { job } = (item.input ?? {}) as { job?: unknown };
  const name = typeof job === 'string' ? started.get(job) : undefined;
  if (typeof job !== 'string' || name === undefined) return;
  row.jobs ??= new Map();
  row.jobs.set(job, name);
}

/**
 * What the conversation shows: tool calls next to each other become one row with the thinking
 * between them inside it. Thinking before an answer stands alone. Crew calls become cards only with
 * `crewCards` (the 協作 page), where the smaller ones stay tool calls like any other.
 */
export function groupRows(items: readonly ChatItem[], crewCards = false): readonly Row[] {
  const rows: Row[] = [];
  const started = new Map<string, string>();
  const moved = movedCallsOf(items);
  let group: OpenGroup | null = null;
  let tasks: { kind: 'tasks'; id: string; tools: ToolItem[] } | null = null;
  let held: ThinkingItem[] = [];
  let before: ChatItem | undefined;
  for (const each of items) {
    const isSaid = isSaidByPlan(each, before);
    // The turn that came to the plan ends between the two.
    if (each.kind !== 'turn_summary') before = each;
    if (isSaid || leavesNoRow(each)) continue;
    const item = each.kind === 'tool' ? moved.settled(each) : each;
    if (item.kind === 'thinking') {
      held.push(item);
      if (held.length === 1) tasks = null;
    } else if (crewCards && item.kind === 'tool' && isCrewCard(crewToolOf(item.tool), item.input)) {
      rows.push(...held, { kind: 'crewCard', id: item.id, tool: item });
      group = null;
      tasks = null;
      held = [];
    } else if (item.kind === 'tool' && item.isTask) {
      rows.push(...held);
      group = null;
      held = [];
      if (!tasks) {
        tasks = { kind: 'tasks', id: item.id, tools: [] };
        rows.push(tasks);
      }
      tasks.tools.push(item);
    } else if (item.kind === 'tool') {
      tasks = null;
      if (!group) {
        group = { kind: 'tools', id: item.id, entries: [], tools: [] };
        rows.push(group);
      }
      group.entries.push(...held);
      addCall(group, item, started);
      held = [];
    } else {
      const row = item.kind === 'task_result' ? moved.told(item) : item;
      if (!row) continue;
      rows.push(...held, row);
      group = null;
      tasks = null;
      held = [];
    }
  }
  // Thinking after the calls of a line still open stays in it: as its own row it would come and
  // go between calls and make the conversation jump.
  if (group) group.entries.push(...held);
  else rows.push(...held);
  return keepLastResumed(rows);
}

export type Segment =
  | { kind: 'prompt'; row: Row }
  /** Where the conversation went on after it stopped, between turns (`resumedMarks.ts`). */
  | { kind: 'mark'; row: Row }
  | {
      kind: 'turn';
      key: string;
      rows: readonly Row[];
      /** False for what came before the first prompt of all: there is no reply to act on. */
      answers: boolean;
      /** The row that closed it when the turn ended live; saved turns have none. */
      summary: TurnSummaryItem | null;
      /** Whether a line with the turn's actions goes under it. */
      hasLine: boolean;
    };

type TurnSegment = Extract<Segment, { kind: 'turn' }>;
type OpenTurn = TurnSegment & { rows: Row[] };

/** The calls a row draws, if it draws calls. */
function callsOf(row: Row): readonly ToolItem[] | null {
  switch (row.kind) {
    case 'tools':
    case 'tasks':
      return row.tools;
    case 'crewCard':
      return [row.tool];
    default:
      return null;
  }
}

function holdsReplyOrCall(rows: readonly Row[]): boolean {
  return rows.some((row) => row.kind === 'assistant' || callsOf(row) !== null);
}

/**
 * A person's prompts, and between them everything said in reply as one turn: its actions sit under
 * the whole of it. A turn is keyed by the prompt before it, so it keeps its place as rows arrive,
 * and as the window slides past that prompt: `promptBefore` is the last one above the window. A
 * turn that ended live closes at its summary, and what comes after starts a turn of its own,
 * keyed by that summary. A mark where the conversation went on closes the turn before it the
 * same way, and stands between the turns.
 */
export function segmentRows(
  rows: readonly Row[],
  promptBefore: string | null = null,
  isAfterSummary = false,
): readonly Segment[] {
  const segments: Segment[] = [];
  const turns: { turn: OpenTurn; isAfterSummary: boolean }[] = [];
  let turn: OpenTurn | null = null;
  let after = promptBefore;
  let afterSummary = isAfterSummary;
  const open = (): OpenTurn => {
    const next: OpenTurn = {
      kind: 'turn',
      key: `turn-${after ?? 'start'}`,
      rows: [],
      answers: after !== null,
      summary: null,
      hasLine: false,
    };
    segments.push(next);
    turns.push({ turn: next, isAfterSummary: afterSummary });
    return next;
  };
  for (const row of rows) {
    if (isPrompt(row)) {
      segments.push({ kind: 'prompt', row });
      turn = null;
      after = row.id;
      afterSummary = false;
    } else if (row.kind === 'turn_summary') {
      (turn ?? open()).summary = row;
      turn = null;
      after = row.id;
      afterSummary = true;
    } else if (isResumedMark(row)) {
      segments.push({ kind: 'mark', row });
      turn = null;
      after = row.id;
      afterSummary = true;
    } else {
      turn ??= open();
      turn.rows.push(row);
    }
  }
  for (const { turn: each, isAfterSummary: follows } of turns) {
    // What follows a summary (a task that ended, a notice) is part of no reply unless Claude spoke.
    each.hasLine = each.summary !== null || (follows ? holdsReplyOrCall(each.rows) : each.answers);
  }
  return segments;
}

/** The last prompt among the rows that are not drawn, which the first turn drawn answers. */
export function lastPromptBefore(rows: readonly Row[], end: number): string | null {
  for (let index = end - 1; index >= 0; index -= 1) {
    const row = rows[index];
    if (row && isPrompt(row)) return row.id;
  }
  return null;
}

/** Where the first turn drawn starts: after the last prompt, summary or mark that is not drawn. */
export function segmentStartBefore(
  rows: readonly Row[],
  end: number,
): { after: string | null; isAfterSummary: boolean } {
  for (let index = end - 1; index >= 0; index -= 1) {
    const row = rows[index];
    if (row && isPrompt(row)) return { after: row.id, isAfterSummary: false };
    if (row?.kind === 'turn_summary' || (row && isResumedMark(row))) {
      return { after: row.id, isAfterSummary: true };
    }
  }
  return { after: null, isAfterSummary: false };
}

/** The item a row shows first, which its drawn element names. */
export function firstItemOf(row: Row): string {
  return callsOf(row)?.[0]?.id ?? row.id;
}

/** All a turn said, as copying it should give it. */
export function replyText(rows: readonly Row[]): string {
  return rows.flatMap((row) => (row.kind === 'assistant' ? [row.text] : [])).join('\n\n');
}

/** The calls a turn's rows draw, for what they changed. */
export function turnCalls(rows: readonly Row[]): readonly ToolItem[] {
  return rows.flatMap((row) => callsOf(row) ?? []);
}

/** Every item a row draws, in conversation order: what find looks through. */
export function drawnItems(rows: readonly Row[]): readonly ChatItem[] {
  const items: ChatItem[] = [];
  for (const row of rows) {
    if (row.kind === 'tools') items.push(...row.entries);
    else if (row.kind === 'tasks') items.push(...row.tools);
    else if (row.kind === 'crewCard') items.push(row.tool);
    else if (row.kind !== 'turn_summary' && row.kind !== 'own') items.push(row);
  }
  return items;
}

/**
 * The conversation's first message, when the rows reach back to it: no earlier rows to load and
 * no history cut short ahead of it. Only that message may be a sub-session's brief; a later one
 * that reads like one is drawn as what it is.
 */
export function openingPromptId(rows: readonly Row[], hasEarlier = false): string | null {
  if (hasEarlier) return null;
  for (const row of rows) {
    if (row.kind === 'notice' && row.code === 'history_partial') return null;
    if (row.kind === 'user') return row.id;
  }
  return null;
}

/** Which row draws each item. */
export function rowIndexOf(rows: readonly Row[]): ReadonlyMap<string, number> {
  const index = new Map<string, number>();
  rows.forEach((row, at) => {
    if (row.kind === 'tools') for (const entry of row.entries) index.set(entry.id, at);
    else if (row.kind === 'tasks') for (const tool of row.tools) index.set(tool.id, at);
    else index.set(row.id, at);
  });
  return index;
}
