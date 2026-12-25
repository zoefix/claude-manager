// What this session has running on the side: subagents, background commands and whatever else the
// CLI reports, as the daemon's desktop frame tells it (`viewer/toDesktopState.ts`).
import type { ChatItem, ToolChild } from '../chatModel';

const MAX_RESULT_CHARS = 256 * 1024;

export type TaskKind = 'agent' | 'shell' | 'monitor' | 'workflow' | 'other';
export type TaskState = 'running' | 'done' | 'failed' | 'stopped';

export interface BackgroundTask {
  /** The tool call that started it when there was one, else the CLI's own id for it. */
  id: string;
  kind: TaskKind;
  title: string;
  /** Which agent it runs, or the CLI's word for a kind of task this view has no name for. */
  detail: string;
  command: string;
  state: TaskState;
  /** Outlives the call that started it: the turn may end while it runs. */
  isBackground: boolean;
  /** Null for a task read from a saved session, whose times were not kept. */
  startedAt: number | null;
  endedAt: number | null;
  /** What the CLI calls it: an agent's id, or the id of a background task. */
  cliId: string | null;
  /** What a subagent called, in order. */
  steps: readonly ToolChild[];
  /** The CLI's own line on how it ended. */
  summary: string;
  /** A subagent's answer, or the tail of what a command wrote. */
  result: string;
  /** The subagent handed its report back: anything else that comes as its result only points to it. */
  isHandedBack: boolean;
  isCleared: boolean;
  /** What a subagent's latest request ran on, as the CLI names it; null until it has said. */
  model: string | null;
  effort: string | null;
  /** The branch of the worktree a subagent works in (its folder's name when unknown); null in none. */
  branch: string | null;
  /** The `cliId` of the subagent that started it; absent for one of the main loop. */
  parent?: string;
  /** A stop asked elsewhere waits for the CLI's answer (the daemon's engine says). */
  isStopping?: true;
  /** What it writes could not be read when last looked at: `result` is older, or nothing. */
  isUnreadable?: true;
}

/** What the last look at a running command's output found. */
export interface TaskOutput {
  /** The latest that could be read; null when none ever was. */
  text: string | null;
  isUnreadable: boolean;
}

/** A subagent's model and effort, as one of its requests or its saved session gives them. */
export interface AgentRun {
  model: string;
  effort: string | null;
}

/** What one entry of the CLI's in-flight list says. */
export interface InFlightTask {
  id: string;
  type: string;
  description: string;
  command: string;
  detail: string;
}

export interface TaskEnd {
  task: string | null;
  tool: string | null;
  status: string;
  summary: string;
  result: string;
}

export interface LaunchedTask {
  id: string;
  name: string;
}

export function isFinished(task: BackgroundTask): boolean {
  return task.state !== 'running';
}

/** Whether a call starts a task, going by what it asks for. A command can still move there later. */
export function taskKindOf(tool: string, input: unknown): TaskKind | null {
  if (tool === 'Agent' || tool === 'Task') return 'agent';
  if (tool === 'Monitor') return 'monitor';
  if (tool === 'Workflow') return 'workflow';
  if (tool === 'Bash' && field(input, 'run_in_background') === true) return 'shell';
  return null;
}

function field(input: unknown, key: string): unknown {
  return typeof input === 'object' && input !== null
    ? (input as Record<string, unknown>)[key]
    : undefined;
}

function update(
  tasks: readonly BackgroundTask[],
  matches: (task: BackgroundTask) => boolean,
  change: (task: BackgroundTask) => BackgroundTask,
): readonly BackgroundTask[] {
  return tasks.map((task) => (matches(task) ? change(task) : task));
}

export type TaskResultItem = Extract<ChatItem, { kind: 'task_result' }>;

export function clearFinished(tasks: readonly BackgroundTask[]): readonly BackgroundTask[] {
  return update(tasks, isFinished, (task) => ({ ...task, isCleared: true }));
}

export function revealTasks(
  tasks: readonly BackgroundTask[],
  ids: readonly string[],
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) => task.isCleared && ids.includes(task.id),
    (task) => ({ ...task, isCleared: false }),
  );
}

/** A running command's output, the latest the CLI gave; once it ended, its end says the rest. */
export function setOutput(
  tasks: readonly BackgroundTask[],
  cliId: string,
  { text, isUnreadable }: TaskOutput,
): readonly BackgroundTask[] {
  return update(
    tasks,
    (task) =>
      task.cliId === cliId &&
      !isFinished(task) &&
      (isUnreadable || (text !== null && task.result !== text)),
    (task) => ({
      ...task,
      ...(text === null ? {} : { result: text.slice(0, MAX_RESULT_CHARS) }),
      ...(isUnreadable ? { isUnreadable } : {}),
    }),
  );
}

/** How long it has run or ran; null when that isn't known. */
export function taskDuration(task: BackgroundTask, now: number): number | null {
  if (task.startedAt === null) return null;
  return (task.endedAt ?? now) - task.startedAt;
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are the target.
const TERMINAL_CODES = /\u001b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\u0007]*\u0007|[@-Z\\^_])/g;

/** What a command wrote, as it would read: no color codes, and a redrawn line at its last state. */
export function plainOutput(text: string): string {
  return text
    .replace(TERMINAL_CODES, '')
    .split('\n')
    .map((line) => line.replace(/\r+$/, '').split('\r').pop() ?? '')
    .join('\n');
}

/** `(exit code 1: No matches found)`, `with exit code 2` out of the CLI's line on a command's end. */
export function exitOf(summary: string): { code: number; note: string } | null {
  const match = /(?:\(|\bwith )exit code (\d+)(?::\s*([^)]*))?\)?\s*$/.exec(summary);
  return match ? { code: Number(match[1]), note: match[2] ?? '' } : null;
}
