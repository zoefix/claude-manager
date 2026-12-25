// What the chat view asks of the session: a prompt, an abort, the model and effort to run on, the
// modes it switches, and the lists and meters it shows.
import type { EngineInterface, SessionUsage, TurnCompleteInput } from 'claude-code';
import { call, closeLink, cutText, freshStreak, hasLink, push, retryAfter } from './channel.ts';
import { switchEffort } from './effort.ts';
import { noteOwnWords, noteStop } from './held.ts';
import { answerMcp, reconnectMcp } from './mcp.ts';
import { switchModel } from './model.ts';
import { readModes, setFast, setOutputStyle } from './modes.ts';
import { runPrinting } from './printed.ts';
import { changeAgents } from './sessions.ts';
import { sendTaskOutput, stopTask } from './tasks.ts';

const MAX_NOTICE_CHARS = 300;

interface BridgeCommand {
  type?: string;
  requestId?: string;
  text?: string;
  mode?: string;
  over?: string;
  note?: string;
  level?: string;
  model?: string;
  name?: string;
  isOn?: boolean;
  task?: string;
  server?: string;
  /** What the bridge found configured, with `read_mcp`. */
  configured?: unknown;
  /** Whom a sub-session can be with and what is said of them, with `session_agents`. */
  agents?: unknown;
  about?: unknown;
}

let runningTurn: string | null = null;
/** What the session had cost as the main turn in flight started. */
let costAtStart: number | null = null;

/** The main loop's turn in flight, which an abort from the view ends. */
export function setRunningTurn(turn: string | null) {
  runningTurn = turn;
}

/**
 * Ends the running turn. Its note waits for the next request, so whoever sends the next prompt,
 * the view or the CLI itself, the model reads the note once with it and the person never sees it.
 * A note added as that turn starts would be too late: 2.1.333 carries it on the request after.
 */
async function abortTurn($: EngineInterface, turnId: string, note: string | undefined) {
  noteStop(turnId);
  try {
    await $.turn.abort({ turnId });
  } catch {
    // The turn had ended by itself: nothing was cut short.
    return;
  }
  if (note === undefined) return;
  try {
    await $.session.append({ message: { type: 'user', content: [{ type: 'text', text: note }] } });
  } catch (error) {
    $.ui.log(`cm: no note on the abort: ${cutText(String(error), 200)}`, { to: 'debug' });
  }
}

function pushUsage(usage: SessionUsage) {
  push({ kind: 'usage', context: usage.context, rateLimits: usage.rateLimits, cost: usage.cost });
}

export async function reportUsage($: EngineInterface) {
  pushUsage(await $.session.usage());
}

export async function usageNow($: EngineInterface): Promise<SessionUsage | null> {
  try {
    return await $.session.usage();
  } catch {
    return null;
  }
}

function costOf(usage: SessionUsage | null): number | null {
  const usd = usage?.cost?.usd;
  return typeof usd === 'number' && Number.isFinite(usd) ? usd : null;
}

function isCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0;
}

/** A switch's word for its command, never blank: `/model` alone opens its menu in the terminal. */
function isChoice(value: unknown): value is string {
  return typeof value === 'string' && value.trim() !== '';
}

/** A main turn starts: what it costs is the session's total at its end less this. */
export async function noteTurnStart($: EngineInterface) {
  costAtStart = costOf(await usageNow($));
}

/** The session's usage as a main turn ended, read once, and what the turn cost. */
export interface TurnReading {
  usage: SessionUsage | null;
  /** The growth of the session's cost over the turn; null when either end was not read. */
  spent: number | null;
}

/** Reads the usage as a main turn ends, for the view and the monitoring record alike. */
export async function readTurnEnd($: EngineInterface): Promise<TurnReading> {
  const usage = await usageNow($);
  const costAtEnd = costOf(usage);
  const spent = costAtStart !== null && costAtEnd !== null ? costAtEnd - costAtStart : null;
  costAtStart = null;
  return { usage, spent: spent !== null && spent >= 0 ? spent : null };
}

/** The numbers of a main turn that ended, each left out when the CLI gave none. */
function turnNumbers(e: TurnCompleteInput, spent: number | null) {
  const numbers: Record<string, unknown> = {};
  if (Number.isFinite(e.durationMs) && e.durationMs >= 0) {
    numbers.durationMs = Math.round(e.durationMs);
  }
  const used = e.usage;
  const tokens = used && {
    input: used.input_tokens,
    output: used.output_tokens,
    cacheRead: used.cache_read_input_tokens,
    cacheWrite: used.cache_creation_input_tokens,
  };
  if (tokens && Object.values(tokens).every(isCount)) numbers.usage = tokens;
  if (spent !== null) numbers.costUsd = spent;
  return numbers;
}

/**
 * Tells the view a main turn ended, with its numbers, and the session's usage from one reading.
 * `isCut`: Claude Code cut it short by itself, and nobody stopped it.
 */
export function reportTurnEnd(
  e: TurnCompleteInput,
  detail: string,
  reading: TurnReading,
  isCut: boolean,
) {
  push({
    kind: 'turn_end',
    turn: e.turnId,
    reason: e.reason,
    detail,
    ...(isCut ? { isCut } : {}),
    ...turnNumbers(e, reading.spent),
  });
  if (reading.usage) pushUsage(reading.usage);
}

async function reportContext($: EngineInterface) {
  const { context } = await $.session.usage({ breakdown: 'summary' });
  const breakdown = context.breakdown;
  if (!breakdown) return;
  push({
    kind: 'context',
    model: breakdown.model,
    total: breakdown.totalTokens,
    max: breakdown.maxTokens,
    percent: breakdown.percentage,
    categories: breakdown.categories.map((item) => ({
      name: item.name,
      tokens: item.tokens,
      kind: item.kind,
    })),
  });
}

function reportSubmitFailed(reason: string) {
  push({ kind: 'notice', code: 'submit_failed', detail: cutText(reason, MAX_NOTICE_CHARS) });
}

/** Ultracode has no setting of its own: `/effort` turns it on for this session and says if it can't. */
async function setUltracode($: EngineInterface, isOn: boolean) {
  const text = await runPrinting($, 'effort', isOn ? 'ultracode on' : 'ultracode off');
  push({ kind: 'ultracode', isOn, text: cutText(text, 500) });
}

/**
 * What the view hears of a fill: refused, the engine's own reason, or `unknown` for a hook's
 * refusal, which carries none.
 */
export function filledAnswer(filled: { isFilled: boolean; refusal?: string }) {
  const isFilled = filled.isFilled === true;
  return { isFilled, refusal: isFilled ? null : (filled.refusal ?? 'unknown') };
}

/** Its words alone: an image's place in the box, and how the words are spaced, left out. */
function wordsOf(text: string): string {
  return text
    .replace(/\[Image #\d+\]/g, ' ')
    .split(/\s+/)
    .filter((word) => word !== '')
    .join(' ');
}

/**
 * The box holds `over`, which the CLI gave back: it stays as it is, ready for Enter, or goes when
 * `next` is blank.
 */
async function keepPrompt($: EngineInterface, over: string, next: string) {
  const draft = (await $.prompt.read()).text;
  if (draft.trim() === '') return { isFilled: false, refusal: 'absent' };
  if (wordsOf(draft) !== wordsOf(over)) return { isFilled: false, refusal: 'draft' };
  const kept = draft.endsWith(' ') ? draft : `${draft} `;
  const text = next.trim() === '' ? '' : kept;
  return filledAnswer(await $.prompt.fill({ text, mode: 'replace' }));
}

/**
 * Writes a prompt into the terminal's box, for the app to send with Enter: the CLI expands `@`
 * mentions in what is typed there, never in a plugin's own prompt. A replace never goes over
 * what the person has typed there.
 */
async function fillPrompt(
  $: EngineInterface,
  requestId: string,
  text: string,
  mode: 'replace' | 'append',
  over: string | undefined,
) {
  let answer: { isFilled: boolean; refusal: string | null };
  try {
    if (over !== undefined) {
      answer = await keepPrompt($, over, text);
    } else {
      const draft = mode === 'replace' ? (await $.prompt.read()).text : '';
      answer =
        draft.trim() === ''
          ? filledAnswer(await $.prompt.fill({ text, mode }))
          : { isFilled: false, refusal: 'draft' };
    }
  } catch {
    answer = { isFilled: false, refusal: 'unknown' };
  }
  push({ kind: 'prompt_filled', requestId, ...answer });
}

async function handle($: EngineInterface, command: BridgeCommand) {
  const { requestId } = command;
  const hasRequest = typeof requestId === 'string';
  // The five below wait on the terminal or on an idle session, so none may hold up a later abort.
  if (command.type === 'fill_prompt' && hasRequest && typeof command.text === 'string') {
    if (command.mode === 'replace' || command.mode === 'append') {
      void fillPrompt($, requestId, command.text, command.mode, command.over);
    }
  } else if (command.type === 'stop_task' && hasRequest && typeof command.task === 'string') {
    void stopTask($, requestId, command.task);
  } else if (command.type === 'set_fast' && hasRequest && typeof command.isOn === 'boolean') {
    void setFast($, requestId, command.isOn);
  } else if (
    command.type === 'set_output_style' &&
    hasRequest &&
    typeof command.name === 'string'
  ) {
    void setOutputStyle($, requestId, command.name);
  } else if (command.type === 'read_modes') {
    void readModes($);
  } else if (command.type === 'read_mcp') {
    // Waits up to a moment on each server, so it must not hold up a later abort.
    void answerMcp($, command.configured);
  } else if (command.type === 'reconnect_mcp' && hasRequest && typeof command.server === 'string') {
    // Runs once the session is idle, so it must not hold up a later abort.
    void reconnectMcp($, requestId, command.server);
  } else if (command.type === 'submit' && typeof command.text === 'string') {
    // Resolves only as its turn starts, so it must not hold up a later abort.
    void $.prompt.submit({ text: command.text, asUser: true }).then(
      (entered) => {
        // A hook refused it, or the engine did: no turn comes of it.
        if (typeof entered.drop === 'string') reportSubmitFailed(entered.drop);
      },
      (error: unknown) => reportSubmitFailed(String(error)),
    );
  } else if (command.type === 'own_words' && typeof command.text === 'string') {
    noteOwnWords(command.text);
  } else if (command.type === 'abort' && runningTurn) {
    void abortTurn($, runningTurn, command.note);
  } else if (command.type === 'switch_effort' && hasRequest && isChoice(command.level)) {
    // Waits until the session is idle, so it must not hold up a later abort.
    void switchEffort($, requestId, command.level);
  } else if (command.type === 'switch_model' && hasRequest && isChoice(command.model)) {
    // Waits until the session is idle, so it must not hold up a later abort.
    void switchModel($, requestId, command.model);
  } else if (command.type === 'usage') {
    await reportUsage($);
  } else if (command.type === 'context') {
    await reportContext($);
  } else if (command.type === 'set_ultracode') {
    // Runs once the session is idle, so it must not hold up a later abort.
    void setUltracode($, command.isOn === true);
  } else if (command.type === 'read_task_output' && typeof command.task === 'string') {
    sendTaskOutput($, command.task);
  } else if (command.type === 'session_agents') {
    await changeAgents($, { agents: command.agents, about: command.about });
  } else if (command.type === 'list_models') {
    const rows = await $.config.list();
    const options = rows.find((row) => row.key === 'model')?.options ?? [];
    push({ kind: 'models', options: options.slice(0, 40) });
  } else if (command.type === 'list_commands') {
    const list = await $.command.list();
    push({
      kind: 'commands',
      list: list.slice(0, 200).map((item) => ({
        name: item.name,
        description: cutText(item.description, 200),
      })),
    });
  }
}

/** Takes the view's commands for as long as the bridge answers. */
export async function receive($: EngineInterface) {
  const streak = freshStreak();
  while (hasLink()) {
    let commands: BridgeCommand[] = [];
    try {
      commands = (await call($, 'GET', '/commands')).commands ?? [];
      Object.assign(streak, freshStreak());
    } catch (error) {
      if (!(await retryAfter($, streak, error))) closeLink();
      continue;
    }
    for (const command of commands) {
      // One command that fails must not end the loop: every later one, an abort too, would be lost.
      await handle($, command).catch((error: unknown) => {
        $.ui.log(`cm: ${String(command.type)} failed: ${cutText(String(error), 200)}`, {
          to: 'debug',
        });
      });
    }
  }
}
