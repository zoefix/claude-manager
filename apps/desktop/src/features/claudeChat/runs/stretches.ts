// The lines a run of calls is told in when more of the same shares one. A call joins the line right
// above it or starts its own, so a line never comes or goes above what is being read: thinking
// between two calls stays with them, and only Claude's own words (which end a run) part them.
import type { ChatItem, ToolItem } from '../chatModel';
import { isFailed } from '../toolActivity';
import { hostJobState, isLeftRunning, wasMoved } from '../tools/hostCommand';
import { type CallEnd, type CallKind, callEnd, callKind } from './callKinds';
import { stageOf } from './commandWords';

export type ThinkingEntry = Extract<ChatItem, { kind: 'thinking' }>;
export type ToolEntry = ToolItem | ThinkingEntry;

export type Family = CallKind['family'];
/** Commands started in the background, by the id each job goes by. */
export type JobNames = ReadonlyMap<string, string>;

export interface Stretch {
  kind: 'stretch';
  /** Its first call's id: it stays the same line as more join. */
  id: string;
  family: Family;
  entries: readonly ToolEntry[];
  tools: readonly ToolItem[];
  kinds: readonly CallKind[];
  jobs: JobNames;
}

export type StretchPart = Stretch | { kind: 'thinking'; id: string; entry: ThinkingEntry };

/** A line that may still take the next call. */
interface Open extends Stretch {
  key: string | null;
  entries: ToolEntry[];
  tools: ToolItem[];
  kinds: CallKind[];
}

const NO_JOBS: JobNames = new Map();

/** What a call shares with the ones it may join; null when it stands alone. */
function keyOf(kind: CallKind): string | null {
  switch (kind.family) {
    case 'alone':
      return null;
    case 'look':
    case 'edit':
    case 'follow':
      return `${kind.family} ${kind.onHost}`;
    case 'command':
      return `command ${kind.onHost} ${kind.name}`;
    case 'tool':
      return `tool ${kind.name}`;
    case 'turnedDown':
      return `turnedDown ${kind.would} ${kind.would === 'edit' ? '' : kind.name}`;
    default:
      return kind.family;
  }
}

/**
 * A command started in the background opens its own line, unless several start side by side. No
 * look is at one the CLI moved there: it goes by no job.
 */
function joins(open: Open, kind: CallKind, key: string | null): boolean {
  if (key === null || key !== open.key) return false;
  if (kind.family !== 'follow') return true;
  const before = open.tools.at(-1);
  if (kind.starts === null) return before === undefined || !wasMoved(before);
  const last = open.kinds.at(-1);
  return last?.family === 'follow' && last.starts !== null;
}

const byItself = (entry: ThinkingEntry): StretchPart => ({ kind: 'thinking', id: entry.id, entry });

/** `known`: the jobs started earlier in the conversation that this run asks after. */
export function splitStretches(
  entries: readonly ToolEntry[],
  known: JobNames = NO_JOBS,
): StretchPart[] {
  const parts: StretchPart[] = [];
  const jobs = new Map(known);
  let open: Open | null = null;
  let held: ThinkingEntry[] = [];
  for (const entry of entries) {
    if (entry.kind === 'thinking') {
      held.push(entry);
      continue;
    }
    const kind = callKind(entry);
    if (kind.family === 'follow' && kind.starts && kind.job) jobs.set(kind.job, kind.starts);
    const key = keyOf(kind);
    if (open && joins(open, kind, key)) {
      open.entries.push(...held, entry);
      open.tools.push(entry);
      open.kinds.push(kind);
    } else {
      parts.push(...held.map(byItself));
      open = {
        kind: 'stretch',
        id: entry.id,
        family: kind.family,
        key,
        entries: [entry],
        tools: [entry],
        kinds: [kind],
        jobs,
      };
      parts.push(open);
    }
    held = [];
  }
  // Thinking after the last call stays in its line, as it may yet be thinking between two calls.
  if (open) open.entries.push(...held);
  else parts.push(...held.map(byItself));
  return parts;
}

/** Whether a background command a line follows still ran when it was last heard of. */
export function isJobGoing(stretch: Stretch): boolean {
  const isGoing = new Map<string, boolean>();
  stretch.kinds.forEach((kind, at) => {
    const tool = stretch.tools[at];
    if (tool && wasMoved(tool)) isGoing.set(tool.id, isLeftRunning(tool));
    if (kind.family !== 'follow' || kind.job === null) return;
    const state = tool ? hostJobState(tool) : null;
    if (state) isGoing.set(kind.job, state === 'running');
    else if (kind.starts !== null) isGoing.set(kind.job, true);
  });
  return [...isGoing.values()].includes(true);
}

/** How a line ended: of a background command, what was last heard of it; null while a call runs. */
export function stretchEnd({ family, tools }: Stretch): CallEnd | null {
  const heard =
    family === 'follow' ? tools.findLast((tool) => hostJobState(tool) !== null) : undefined;
  const last = tools.at(-1);
  if (!last || last.state === 'running') return null;
  return callEnd(last.state === 'done' && heard ? heard : last);
}

/** The calls that failed; one background command that did is told of once. */
export function failuresOf({ tools, kinds }: Stretch): ToolItem[] {
  const told = new Set<string>();
  return tools.filter((tool, at) => {
    if (!isFailed(tool)) return false;
    const kind = kinds[at];
    if (kind?.family !== 'follow' || kind.job === null || tool.state === 'error') return true;
    if (told.has(kind.job)) return false;
    told.add(kind.job);
    return true;
  });
}

/** How long the calls themselves took, counted once where they ran side by side. */
export function timeSpent(tools: readonly ToolItem[], now: number): number | null {
  const spans = tools
    .flatMap(({ startedAt, endedAt, state }) => {
      if (startedAt === undefined) return [];
      const end = endedAt ?? (state === 'running' ? now : undefined);
      return end === undefined ? [] : [[startedAt, Math.max(startedAt, end)] as const];
    })
    .sort(([a], [b]) => a - b);
  if (spans.length === 0) return null;
  let total = 0;
  let until = Number.NEGATIVE_INFINITY;
  for (const [start, end] of spans) {
    total += Math.max(0, end - Math.max(start, until));
    until = Math.max(until, end);
  }
  return total;
}

/** For a background command: from its start, or the first look at it, to the last word of it. */
export function timeFollowed(stretch: Stretch, now: number, isGoing: boolean): number | null {
  const start = stretch.tools[0]?.startedAt;
  if (start === undefined) return null;
  // Of several started side by side the first may be the last one over. A call that only says that
  // its command began may have waited for that, or for as long as the CLI does: it is no end of it.
  const ends = stretch.tools.flatMap((tool) =>
    stageOf(tool, false) === 'started' ? [] : (tool.endedAt ?? []),
  );
  if (!isGoing && ends.length === 0) return null;
  return Math.max(0, (isGoing ? now : Math.max(...ends)) - start);
}
