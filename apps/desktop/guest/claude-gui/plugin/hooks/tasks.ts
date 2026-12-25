// What the session works on beside its conversation, as the view lists it: the task list, the
// background tasks a call leaves running (and the stop of one the view asks for), and what each
// subagent runs on.
import type { EngineInterface } from 'claude-code';
import { cutText, MAX_RESULT_CHARS, push } from './channel.ts';

const MAX_TASK_OUTPUT_BYTES = 16 * 1024;
const MAX_NOTIFICATIONS_KEPT = 256;
const MAX_AGENTS_KEPT = 256;
const TAIL_TIMEOUT_MS = 3000;
const MAX_STOP_TEXT_CHARS = 300;
const STOP_CONSENT =
  'The user pressed "Stop" on this background task in the Claude Manager chat view.';

export const PLAN_GUIDE =
  'When work takes more than one step, keep the person informed with the update_plan tool: call it ' +
  'with the whole list when you start and again as each step changes, one step in_progress at a ' +
  'time, each a short imperative phrase. Skip it for a single quick action or a plain answer.';

const tasks = new Map<string, { content: string; status: string }>();
let hasPlanTool = false;
/** Where each background command writes, by the id the CLI gave it. */
const outputFiles = new Map<string, string>();
const seenNotifications = new Set<string>();
/** What each subagent's latest request ran on, so a step that changes nothing sends nothing. */
const agentRuns = new Map<string, { model: string; effort: string | number | null }>();
/** Subagents the view has heard of: a step can come before the spawn that names the agent. */
const announcedAgents = new Set<string>();
/** The tasks this plugin is stopping, each with how many of its stops are under way. */
const stopping = new Map<string, number>();

/** Offers the model the tool that keeps the view's task list, listed as `mcp__cm__update_plan`. */
export async function offerPlanTool($: EngineInterface) {
  await $.tool.register({
    name: 'update_plan',
    description:
      'Shows the person a live task list for multi-step work. Pass the whole list every time; at most one item in_progress.',
    isDeferred: false,
    inputSchema: {
      type: 'object',
      required: ['items'],
      properties: {
        items: {
          type: 'array',
          items: {
            type: 'object',
            required: ['content', 'status'],
            properties: {
              content: { type: 'string' },
              status: { type: 'string', enum: ['pending', 'in_progress', 'completed'] },
            },
          },
        },
      },
    },
  });
  hasPlanTool = true;
}

/** Whether this session registered the plan tool: only a chat tab's does. */
export function isPlanToolOffered(): boolean {
  return hasPlanTool;
}

function pushPlan() {
  push({ kind: 'plan', items: [...tasks.values()] });
}

/** Replaces the task list with the one a call carries. */
export function showPlan(items: { content?: unknown; status?: unknown }[]) {
  tasks.clear();
  items.forEach((item, index) => {
    tasks.set(String(index), { content: String(item?.content), status: String(item?.status) });
  });
  pushPlan();
}

/** Follows the CLI's own task tools, whose tasks the view lists the same way. */
export function followTaskTools(tool: unknown, input: Record<string, unknown>, result: unknown) {
  if (tool === 'TaskCreate' && result) {
    const created = (result as { task?: { id?: string; subject?: string } }).task;
    if (created?.id) {
      tasks.set(created.id, { content: created.subject ?? '', status: 'pending' });
      pushPlan();
    }
  } else if (tool === 'TaskUpdate' && typeof input.taskId === 'string') {
    const known = tasks.get(input.taskId);
    if (known) {
      if (input.status === 'deleted') tasks.delete(input.taskId);
      else if (typeof input.status === 'string') known.status = input.status;
      pushPlan();
    }
  }
}

/**
 * A subagent that reports through its hand-back call leaves the model only a pointer to that call;
 * the report itself rides on the Agent call's record. Withheld, there is none to show.
 */
export function handbackOf(tool: unknown, result: unknown): string | null {
  if ((tool !== 'Agent' && tool !== 'Task') || typeof result !== 'object' || result === null) {
    return null;
  }
  const record = result as { handback?: unknown; handbackReport?: { text?: unknown } };
  if (record.handback === undefined) return null;
  const text = record.handbackReport?.text;
  return typeof text === 'string' ? text : '';
}

/** What goes on in the background after this call returned, if anything. */
function launchOf(tool: unknown, result: unknown): { id: string; name: string } | null {
  if (typeof result !== 'object' || result === null) return null;
  const record = result as Record<string, unknown>;
  const isAgentLaunch =
    (tool === 'Agent' || tool === 'Task') &&
    (record.isAsync === true || record.status === 'async_launched');
  let id: unknown;
  if (tool === 'Bash') id = record.backgroundTaskId;
  else if (tool === 'Monitor' || tool === 'Workflow') id = record.taskId;
  else if (isAgentLaunch) id = record.agentId;
  if (typeof id !== 'string' || !id) return null;
  return { id, name: typeof record.workflowName === 'string' ? record.workflowName : '' };
}

function outputFileOf(result: unknown, text: unknown): string | null {
  const given = (result as { backgroundOutputPath?: unknown } | undefined)?.backgroundOutputPath;
  if (typeof given === 'string' && given) return given;
  const found = typeof text === 'string' && /written to: (.+?\.output)\b/.exec(text);
  return found ? (found[1] ?? null) : null;
}

/** The background task a finished call left running, remembering where a command's output goes. */
export function launchedBy(
  tool: unknown,
  result: unknown,
  text: unknown,
): { id: string; name: string } | null {
  const task = launchOf(tool, result);
  if (task && tool === 'Bash') {
    const file = outputFileOf(result, text);
    if (file) outputFiles.set(task.id, file);
  }
  return task;
}

/** The end of a file that may be far too long to read whole; null when it cannot be read. */
async function tailOf($: EngineInterface, file: string): Promise<string | null> {
  try {
    const { exitCode, stdout } = await $.process.run(
      ['tail', '-c', String(MAX_TASK_OUTPUT_BYTES), '--', file],
      { timeoutMs: TAIL_TIMEOUT_MS },
    );
    return exitCode === 0 ? stdout : null;
  } catch {
    return null;
  }
}

/**
 * Sends what a background command has written so far, when the view asks to see it. The app takes
 * few questions at once and each holds its place until it is answered, so this answers too when
 * there is nothing to read: the file is gone, or no call said where the command writes.
 */
export function sendTaskOutput($: EngineInterface, task: string) {
  const file = outputFiles.get(task);
  void (file ? tailOf($, file) : Promise.resolve(null)).then((text) =>
    push(
      text === null
        ? { kind: 'task_output', task, text: '', isUnreadable: true }
        : { kind: 'task_output', task, text },
    ),
  );
}

/**
 * Whether a call is this plugin's own stop of a task, which the view hears of as `task_stop` alone
 * and never as a tool call of the conversation.
 */
export function isOwnStop(
  tool: unknown,
  input: Record<string, unknown>,
  caller: string,
  plugin: string,
): boolean {
  const task = input.task_id;
  return tool === 'TaskStop' && caller === plugin && typeof task === 'string' && stopping.has(task);
}

/** Stops one background task with the CLI's own tool, as the person asked in the view. */
export async function stopTask($: EngineInterface, requestId: string, task: string) {
  stopping.set(task, (stopping.get(task) ?? 0) + 1);
  let answer: { ok: boolean; text: string };
  try {
    const result = await $.tool.call({ tool: 'TaskStop', task_id: task, consent: STOP_CONSENT });
    answer =
      typeof result.deny === 'string'
        ? { ok: false, text: result.deny }
        : { ok: result.isError !== true, text: result.text ?? '' };
  } catch (error) {
    answer = { ok: false, text: String(error) };
  } finally {
    const left = (stopping.get(task) ?? 1) - 1;
    if (left > 0) stopping.set(task, left);
    else stopping.delete(task);
  }
  push({
    kind: 'task_stop',
    requestId,
    task,
    ok: answer.ok,
    text: cutText(answer.text, MAX_STOP_TEXT_CHARS),
  });
}

function tagOf(text: string, tag: string): string | null {
  const open = `<${tag}>`;
  const start = text.indexOf(open);
  const end = text.lastIndexOf(`</${tag}>`);
  return start < 0 || end < start ? null : text.slice(start + open.length, end).trim();
}

/** A task's own word on how it ended, as the CLI hands it to the model. */
export async function reportNotification($: EngineInterface, text: string) {
  if (!text.includes('<task-notification>') || seenNotifications.has(text)) return;
  if (seenNotifications.size >= MAX_NOTIFICATIONS_KEPT) seenNotifications.clear();
  seenNotifications.add(text);
  const resultAt = text.indexOf('<result>');
  const head = resultAt < 0 ? text : text.slice(0, resultAt);
  const status = tagOf(head, 'status');
  // A monitor's event says something happened, and the monitor goes on.
  if (!status) return;
  const task = tagOf(head, 'task-id');
  const file = task ? outputFiles.get(task) : undefined;
  const output = (file && (await tailOf($, file))) || '';
  if (task) outputFiles.delete(task);
  push({
    kind: 'task_end',
    task,
    tool: tagOf(head, 'tool-use-id'),
    status,
    summary: tagOf(head, 'summary') ?? '',
    result: cutText(tagOf(text, 'result') ?? output, MAX_RESULT_CHARS),
  });
}

/** Makes room for one more: the agent heard of longest ago goes. */
function makeRoom(known: Set<string> | Map<string, unknown>) {
  if (known.size < MAX_AGENTS_KEPT) return;
  const oldest = known.keys().next().value;
  if (oldest !== undefined) known.delete(oldest);
}

function pushAgentRun(agent: string) {
  const run = agentRuns.get(agent);
  if (run) push({ kind: 'agent_step', agent, model: run.model, effort: run.effort });
}

/** A subagent's request is on its way: says what it runs on, when that is news. */
export function reportAgentStep(agent: string, model: string, effort: string | number | null) {
  const last = agentRuns.get(agent);
  if (last && last.model === model && last.effort === effort) return;
  if (!last) makeRoom(agentRuns);
  agentRuns.set(agent, { model, effort });
  if (announcedAgents.has(agent)) pushAgentRun(agent);
}

/** The view now knows the agent, so what it runs on can follow. */
export function announceAgent(agent: string) {
  if (!announcedAgents.has(agent)) {
    makeRoom(announcedAgents);
    announcedAgents.add(agent);
  }
  pushAgentRun(agent);
}
