// 駕駛員's `crew` tools (docs/crew.md〈駕駛員的工具〉) as its conversation holds their calls: which tool
// a call is, what it asked for and what came of it. Whatever does not read as expected is left
// out, so a call never breaks its row.
import type { ToolChild } from '../chatModel';
import { answerOf } from './answer';

export const CREW_TOOLS = [
  'members',
  'start',
  'tasks',
  'read',
  'send',
  'answer',
  'stop',
  'move',
  'merge',
  'close',
  'update',
  'land',
  'propose_lineup',
  'apply_lineup',
  'notes',
  'goals',
  'watch',
  'ask_user',
  'board',
  'machines',
] as const;

export type CrewTool = (typeof CREW_TOOLS)[number];

/** Added to Claude Code directly, or through Claude Desktop's plugin. */
const PREFIX = /^mcp__(?:crew|plugin_cm-desktop_crew)__(.+)$/;

/** The crew tool a call names; `unknown` for one this version does not know; null for another's. */
export function crewToolOf(tool: string): CrewTool | 'unknown' | null {
  const name = PREFIX.exec(tool)?.[1];
  if (name === undefined) return null;
  return (CREW_TOOLS as readonly string[]).includes(name) ? (name as CrewTool) : 'unknown';
}

/** Calls drawn as a card of their own; the others share a quiet line. */
const CARDS: ReadonlySet<CrewTool | 'unknown'> = new Set<CrewTool>([
  'start',
  'answer',
  'merge',
  'update',
  'land',
  'propose_lineup',
]);

/**
 * Whether a call is drawn as a card: a `board` call when it decides, warns, asks or settles;
 * reading the board and answering in it share the quiet line.
 */
export function isCrewCard(tool: CrewTool | 'unknown' | null, input?: unknown): boolean {
  if (tool === 'board') return boardCardKind(boardCallOf({ input, output: '' })) !== null;
  return tool !== null && CARDS.has(tool);
}

type Fields = Record<string, unknown>;

function record(value: unknown): Fields | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Fields)
    : null;
}

const MAX_TEXT = 400;

function text(value: unknown): string {
  return typeof value === 'string' ? value.trim().slice(0, MAX_TEXT) : '';
}

const TASK_ID = /^(?:t[a-z0-9]{5}|[a-z0-9]{4})$/;

/** A task's id where a call or an answer names one: itself, or in an object. */
function taskIn(value: unknown): string | null {
  const given = record(value);
  const id = given ? (taskIn(given.task) ?? text(given.id)) : text(value);
  return id !== null && TASK_ID.test(id) ? id : null;
}

/** Every entry of the answer, whichever name its list goes by, or the answer itself a list. */
function entriesOf(output: string | undefined, names: readonly string[]): Fields[] {
  if (!output) return [];
  const answer = answerOf(output);
  for (const name of names) {
    const list = answer?.[name];
    if (Array.isArray(list)) return list.map(record).filter((entry) => entry !== null);
  }
  const from = output.trim();
  if (from.startsWith('[')) {
    try {
      const list: unknown = JSON.parse(from);
      if (Array.isArray(list)) return list.map(record).filter((entry) => entry !== null);
    } catch {
      // Cut short: what the first object says is all there is.
    }
  }
  return [];
}

/** Why a call was turned down, in its own first line. */
export function refusalIn(item: ToolChild): string | null {
  if (item.state !== 'error') return null;
  const said = item.output ? text(answerOf(item.output)?.error) || item.output : '';
  return (
    said
      .split('\n')
      .find((line) => line.trim() !== '')
      ?.trim() ?? ''
  );
}

export interface StartedTask {
  /** None while the call runs, or when it was turned down. */
  id: string | null;
  title: string;
  member: string;
  /** Why this one was not started. */
  problem: string | null;
}

/** The tasks a `start` call asked for, each with the one it became. */
export function startedTasks(item: ToolChild): StartedTask[] {
  const { tasks } = record(item.input) ?? {};
  const asked = (Array.isArray(tasks) ? tasks : [item.input]).map(record);
  const answers = entriesOf(item.output, ['tasks', 'started', 'results']);
  return asked.flatMap((fields, at) => {
    const answer = answers[at];
    const title = text(fields?.title) || text(answer?.title);
    if (title === '') return [];
    const problem = text(answer?.error) || text(answer?.problem) || text(answer?.refused);
    return [
      {
        id: answer ? taskIn(answer) : null,
        title,
        member: text(fields?.member) || text(answer?.member),
        problem: problem || null,
      },
    ];
  });
}

export interface MergedTask {
  id: string | null;
  title: string;
  result: 'merged' | 'nothing' | 'conflict' | 'refused';
  files: string[];
  reason: string;
}

const RESULTS = ['merged', 'nothing', 'conflict', 'refused'] as const;

/** What a `merge` call did, task by task; the tasks it named while it has not answered. */
export function mergedTasks(item: ToolChild): MergedTask[] {
  return entriesOf(item.output, ['results', 'merges', 'tasks']).flatMap((answer) => {
    const result = RESULTS.find((one) => one === answer.result);
    if (!result) return [];
    const files = Array.isArray(answer.files) ? answer.files : [];
    return [
      {
        id: taskIn(answer),
        title: text(record(answer.task)?.title) || text(answer.title),
        result,
        files: files.filter((file): file is string => typeof file === 'string').slice(0, 50),
        reason: text(answer.reason),
      },
    ];
  });
}

function titleIn(value: unknown, id: string): string {
  const fields = record(value);
  if (!fields) return '';
  if (text(fields.id) === id && text(fields.title) !== '') return text(fields.title);
  for (const name of ['task', 'tasks', 'results', 'merges', 'started']) {
    const held = fields[name];
    for (const each of Array.isArray(held) ? held : [held]) {
      const title = titleIn(each, id);
      if (title !== '') return title;
    }
  }
  return '';
}

/** What a call's own answer called the task: its words stay, whatever became of the task since. */
export function titleInAnswer(item: ToolChild, id: string): string | undefined {
  if (!item.output || item.state === 'error' || !TASK_ID.test(id)) return undefined;
  const whole = titleIn(answerOf(item.output), id);
  if (whole !== '') return whole;
  // Cut short it is no JSON any more; an object's id and title stand in it all the same.
  const cut = new RegExp(`"id"\\s*:\\s*"${id}"[^{}]*?"title"\\s*:\\s*("(?:[^"\\\\]|\\\\.)*")`).exec(
    item.output,
  );
  if (!cut?.[1]) return undefined;
  try {
    return text(JSON.parse(cut[1])) || undefined;
  } catch {
    return undefined;
  }
}

/** The tasks a call is about, by id; an `answer` deciding several commands, each task once. */
export function tasksOfCall(item: ToolChild): string[] {
  const { task, tasks, decisions } = record(item.input) ?? {};
  if (Array.isArray(decisions)) {
    return [...new Set(decisions.flatMap((decision) => taskIn(decision) ?? []))];
  }
  return (Array.isArray(tasks) ? tasks : [task]).flatMap((value) => taskIn(value) ?? []);
}

/** The answer 駕駛員 gave, and the member a `move` names. */
export function answerText(item: ToolChild): string {
  return text(record(item.input)?.answer) || text(record(item.input)?.text);
}

/** A `send` that leaves its words for a task that does not work, without waking it. */
export function leavesMessage(item: ToolChild): boolean {
  return record(item.input)?.wake === false;
}

export type AnswerWent = 'answered' | 'message' | 'nothing' | 'approved' | 'denied' | 'passed_on';

/**
 * What became of an `answer` call: words to a question, a command approved or not, or passed on
 * to the person to decide; with no question open, its words went as a message, or a decision had
 * nothing to decide (docs/crew.md〈駕駛員的工具〉).
 */
export function answerWent(item: ToolChild): AnswerWent {
  const answer = item.output ? answerOf(item.output) : null;
  if (answer?.answered === false) return answer.as === 'message' ? 'message' : 'nothing';
  const asked = record(item.input);
  if (answer?.passed_on === true || asked?.to_person === true) return 'passed_on';
  if (typeof asked?.approve !== 'boolean') return 'answered';
  return asked.approve ? 'approved' : 'denied';
}

/** A yes that stands: the same command, asked again by the task, is approved at once. */
function isStanding(fields: Fields | null): boolean {
  return fields?.always === true && fields.approve === true && fields.to_person !== true;
}

export function approvesAlways(item: ToolChild): boolean {
  return isStanding(record(item.input));
}

/** What 駕駛員 advised of a command it passed on; null where it said neither way. */
export function adviceOf(item: ToolChild): boolean | null {
  const { approve } = record(item.input) ?? {};
  return typeof approve === 'boolean' ? approve : null;
}

export interface Decision {
  id: string | null;
  title: string;
  /** None while the call runs, or where its answer could not be read. */
  result: 'approved' | 'denied' | 'passed_on' | 'refused' | null;
  reason: string;
  /** Approved for the rest of its task. */
  isStanding: boolean;
}

const DECIDED = ['approved', 'denied', 'passed_on', 'refused'] as const;

/** The commands an `answer` decided at once, each with what became of it; null for one alone. */
export function decisionsOf(item: ToolChild): Decision[] | null {
  const { decisions } = record(item.input) ?? {};
  if (!Array.isArray(decisions)) return null;
  const asked = decisions.map(record);
  const answers = entriesOf(item.output, ['results']);
  if (answers.length === 0) {
    return asked.map((fields) => ({
      id: taskIn(fields),
      title: '',
      result: null,
      reason: '',
      isStanding: isStanding(fields),
    }));
  }
  return answers.map((answer, at) => {
    const id = taskIn(answer);
    const question = text(answer.question);
    const fields =
      asked.find(
        (each) =>
          id !== null && taskIn(each) === id && (!question || text(each?.question) === question),
      ) ??
      asked[at] ??
      null;
    return {
      id,
      title: text(record(answer.task)?.title) || text(answer.title),
      result: DECIDED.find((one) => one === answer.result) ?? null,
      reason: text(answer.reason),
      isStanding: answer.result === 'approved' && isStanding(fields),
    };
  });
}

export function memberOfCall(item: ToolChild): string {
  return text(record(item.input)?.member);
}

export interface UpdatedTask {
  /** The tasks it waits for now; null where the call left them as they were. */
  dependsOn: string[] | null;
  uses: string[] | null;
  isFirst: boolean | null;
}

/** What an `update` call changes of what a task waits for. */
export function updatedTask(item: ToolChild): UpdatedTask {
  const { depends_on, uses, first } = record(item.input) ?? {};
  const names = (value: unknown) =>
    Array.isArray(value) ? value.map(text).filter((one) => one !== '') : null;
  return {
    dependsOn: names(depends_on),
    uses: names(uses),
    isFirst: typeof first === 'boolean' ? first : null,
  };
}

export interface LandedAs {
  isLanded: boolean;
  into: string;
  problem: string;
}

/** What a `land` call did; null until it answered. */
export function landedAs(item: ToolChild): LandedAs | null {
  if (!item.output || item.state !== 'done') return null;
  const answer = answerOf(item.output);
  const landing = record(answer?.landing) ?? answer;
  if (!landing) return null;
  const state = text(landing.state) || text(landing.result);
  if (state === '') return null;
  return {
    isLanded: state === 'landed',
    into: text(landing.into),
    problem: text(landing.problem),
  };
}

const LINEUP_ID = /^l[a-z0-9]{5}$/;

/** The lineup a finished `propose_lineup` call made; null while it runs or when refused. */
export function lineupOfCall(item: ToolChild): string | null {
  if (crewToolOf(item.tool) !== 'propose_lineup' || item.state !== 'done' || !item.output) {
    return null;
  }
  const answer = answerOf(item.output);
  const id = text(answer?.lineup) || text(answer?.proposal) || text(record(answer?.lineup)?.id);
  const own = id || text(answer?.id);
  return LINEUP_ID.test(own) ? own : null;
}

/** Member cards a lineup call names. */
export function lineupSize(item: ToolChild): number {
  const fields = record(item.input) ?? {};
  for (const list of [fields.cards, fields.members]) if (Array.isArray(list)) return list.length;
  return 0;
}

export interface BoardCall {
  op: 'read' | 'post' | 'settle' | null;
  kind: 'question' | 'answer' | 'warning' | 'decision' | null;
  /** Task ids or member names, as 駕駛員 gave them. */
  to: string[];
  isToAll: boolean;
  text: string;
  thread: string | null;
  state: 'decided' | 'closed' | 'open' | null;
  /** Whom the post reached, by name, once it answered. */
  reached: string[];
  /** The thread it answered with. */
  answeredThread: string | null;
}

const BOARD_OPS = ['read', 'post', 'settle'] as const;
const BOARD_KINDS = ['question', 'answer', 'warning', 'decision'] as const;
const BOARD_STATES = ['decided', 'closed', 'open'] as const;
const THREAD_ID = /^[a-z0-9]{1,16}$/;

/** What a `board` call asked for and, once answered, whom it reached. */
export function boardCallOf(item: Pick<ToolChild, 'input' | 'output'>): BoardCall {
  const fields = record(item.input) ?? {};
  const answer = item.output ? answerOf(item.output) : null;
  const list = (value: unknown) =>
    Array.isArray(value) ? value.map(text).filter((one) => one !== '') : [];
  const to = list(fields.to);
  const isToAll = to.some((one) => one.toLowerCase() === 'all');
  const reached = Array.isArray(answer?.reached)
    ? answer.reached.flatMap((one) => {
        const name = text(record(one)?.to);
        return name ? [name] : [];
      })
    : [];
  const thread = text(fields.thread);
  const answered = text(answer?.thread);
  return {
    op: BOARD_OPS.find((one) => one === fields.op) ?? null,
    kind: BOARD_KINDS.find((one) => one === fields.kind) ?? null,
    to: to.filter((one) => one.toLowerCase() !== 'all'),
    isToAll,
    text: text(fields.text),
    thread: THREAD_ID.test(thread) ? thread : null,
    state: BOARD_STATES.find((one) => one === fields.state) ?? null,
    reached,
    answeredThread: THREAD_ID.test(answered) ? answered : null,
  };
}

/** What a board call's card says it did; null for one that shares the quiet line. */
export function boardCardKind(
  call: BoardCall,
): 'decided' | 'warned' | 'asked' | 'closed' | 'opened' | null {
  if (call.op === 'settle') {
    if (call.state === 'decided') return 'decided';
    return call.state === 'closed' ? 'closed' : call.state === 'open' ? 'opened' : null;
  }
  if (call.op !== 'post') return null;
  if (call.kind === 'decision') return 'decided';
  if (call.kind === 'warning') return 'warned';
  return call.kind === 'question' ? 'asked' : null;
}
