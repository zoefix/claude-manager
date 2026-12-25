// Sub-sessions: new, full conversations of this account that Claude starts from this one, which
// Claude Manager lists under it. The app opens them, puts the start to the person first unless
// they asked for one, tells this conversation each time one finishes a turn, carries messages to
// them, and switches their model and effort when the person asks for that. The plugin checks what
// the model gave and puts it to the view, nothing more. In an account with another agent beside
// Claude a sub-session can be with that one: the app says which there are, in the words the tool
// gives, and without them the tools are what they always were.
import type { EngineInterface } from 'claude-code';
import { whileInView } from './attention.ts';
import { call, cutText, freshStreak } from './channel.ts';
import { handOver, pollsAgainAfter } from './expiry.ts';

const START_TOOL = 'mcp__cm__start_session';
const SEND_TOOL = 'mcp__cm__send_to_session';
const LIST_TOOL = 'mcp__cm__list_sessions';
const SWITCH_TOOL = 'mcp__cm__set_session_model';
export const SESSION_TOOLS: readonly string[] = [START_TOOL, SEND_TOOL, LIST_TOOL, SWITCH_TOOL];
const TOOLS: ReadonlySet<unknown> = new Set(SESSION_TOOLS);

const MAX_TITLE_CHARS = 80;
const MAX_TEXT_CHARS = 20_000;
const MAX_FOLDER_CHARS = 4096;
const MAX_ID_CHARS = 64;
const MAX_LISTED = 32;
const MAX_REASON_CHARS = 300;
const MAX_STATUS_CHARS = 32;
/** Sub-sessions one switch may name. */
const MAX_NAMED = 64;
/** A model's name or id, or an effort. */
const MAX_NAME_CHARS = 100;
const MAX_EFFORTS = 16;
/** How a switch came out there, both parts of it, Claude Code's own words included. */
const MAX_SAID_CHARS = 800;
/** What the app says of the account's agents: the tool's own words before it stay whole. */
const MAX_ABOUT_CHARS = 2400;
const MAX_AGENTS = 8;
const AGENT_WORD = /^[a-z][a-z0-9_-]{0,19}$/;
const OWN_AGENT = 'claude';

let isOffered = false;

/** Whom a sub-session can be with, by the words `agent` takes, and what the app says of them. */
interface Agents {
  words: string[];
  about: string;
}
/** Null while Claude is the only agent of the account, and the tools say nothing of any. */
let agents: Agents | null = null;

const startDescription = (about: string | undefined) =>
  `Starts a sub-session: a new, separate ${about ? '' : 'Claude Code '}conversation in this same ` +
  'account, which the person sees in the Claude Manager sidebar nested under this conversation ' +
  'and can open, ' +
  'talk to and stop like any other. It starts from the task (prompt) and the background you give ' +
  'it (context), since it sees nothing of this conversation, and works on its own; each time it ' +
  'finishes a turn, a short report of its last reply comes back here as a message. This ' +
  'conversation and its sub-sessions may share a notes folder outside the repository, for ' +
  'hand-over notes and large findings; the result names it when there is one. ' +
  'Use it to split off a substantial, self-contained piece of work that deserves its own ' +
  'conversation. It is not the Agent tool (a subagent works inside this conversation and only ' +
  'returns a result). Set person_asked to true only when the ' +
  "person's latest message explicitly asked to start a separate session or split the work off. " +
  'Even then Claude Manager starts at most one at once for that message, and none at once in a ' +
  'sub-session; otherwise the person is asked first and the call waits for their answer.' +
  (about ? ` ${about}` : '');

const SWITCH_DESCRIPTION =
  'Switches the model, the effort or both of sub-sessions this conversation started that are ' +
  'still open, when the person asks for it: it goes only in a turn their own message began, so ' +
  'ask them first when it is your idea. An idle one switches at once; any other goes on as it ' +
  'is and switches when its turn ends, before its next message. The result says of each whether ' +
  'it is switched, waits, or was not switched and why. list_sessions names the models of this ' +
  "account's model menu, the efforts each takes, and what every sub-session runs on now. Claude " +
  'Code keeps what it is switched to as the default for new conversations of this account too.';

/** What the app says of the account's agents, as it gives it; anything else is none. */
function agentsOf(value: unknown): Agents | null {
  const { agents: given, about } = (value ?? {}) as { agents?: unknown; about?: unknown };
  if (!Array.isArray(given) || given.length === 0 || given.length > MAX_AGENTS) return null;
  const words = given.filter((word): word is string => AGENT_WORD.test(String(word)));
  const said = line(about, MAX_ABOUT_CHARS);
  return words.length === given.length && said ? { words, about: said } : null;
}

/** The app says whose agents the account has, before the tools are offered. */
export function noteAgents(value: unknown) {
  agents = agentsOf(value);
}

/**
 * It says so again, as one was signed in to, added or taken away. The tool is registered anew only
 * where its words change: the model reads its tools whole again after that.
 */
export async function changeAgents($: EngineInterface, value: unknown) {
  const changed = agentsOf(value);
  if (JSON.stringify(changed) === JSON.stringify(agents)) return;
  agents = changed;
  if (isOffered) await offerStart($);
}

async function offerStart($: EngineInterface) {
  await $.tool.register({
    name: 'start_session',
    description: startDescription(agents?.about),
    isDeferred: false,
    inputSchema: {
      type: 'object',
      required: ['title', 'prompt', 'context'],
      properties: {
        title: {
          type: 'string',
          description: `A short title for the sidebar, at most ${MAX_TITLE_CHARS} characters.`,
        },
        prompt: {
          type: 'string',
          description:
            'The task alone: what the new conversation is to do and when it is done. ' +
            'Background goes in context.',
        },
        context: {
          type: 'string',
          description:
            'Background the new conversation needs, because it sees nothing of this one: which ' +
            'memory entries and files to read first; the working environment (folders, how to ' +
            'run and check things); and the hard rules this conversation has been following ' +
            '(language, commit and push rules, subagent limits and the like). Always fill it ' +
            'from what this conversation knows: its memory index, the CLAUDE.md rules it has ' +
            `been following, facts about the environment. At most ${MAX_TEXT_CHARS} characters.`,
        },
        worktree: {
          type: 'boolean',
          description: "Run it in a new git worktree of the folder's repository.",
        },
        folder: {
          type: 'string',
          description: "Absolute folder to work in; this conversation's folder when left out.",
        },
        ...(agents && {
          agent: {
            type: 'string',
            enum: agents.words,
            description: 'Whose agent it is with; the one this conversation is with when left out.',
          },
        }),
        person_asked: {
          type: 'boolean',
          description:
            "True only when the person's latest message explicitly asked for a separate session.",
        },
      },
    },
  });
}

/** Offers the model the sub-session tools, listed as `mcp__cm__start_session` and so on. */
export async function offerSessionTools($: EngineInterface) {
  await offerStart($);
  await $.tool.register({
    name: 'send_to_session',
    description:
      'Sends a message to one of the sub-sessions this conversation started, as its next ' +
      'prompt. It waits while that session is busy or the person is typing there, then goes in ' +
      'as an ordinary message.',
    isDeferred: false,
    inputSchema: {
      type: 'object',
      required: ['session', 'message'],
      properties: {
        session: { type: 'string', description: 'The id start_session or list_sessions gave.' },
        message: { type: 'string' },
      },
    },
  });
  await $.tool.register({
    name: 'list_sessions',
    description:
      'Lists the sub-sessions this conversation started that are still open, with their id, ' +
      'title, folder, status, model and effort, and the models they may be switched to.',
    isDeferred: false,
    inputSchema: { type: 'object', properties: {} },
  });
  await $.tool.register({
    name: 'set_session_model',
    description: SWITCH_DESCRIPTION,
    isDeferred: false,
    inputSchema: {
      type: 'object',
      required: ['person_asked'],
      properties: {
        sessions: {
          type: 'array',
          items: { type: 'string' },
          description:
            'The ids start_session or list_sessions gave; leave it out for all that are open.',
        },
        model: {
          type: 'string',
          description:
            "A name in this account's model menu, such as opus or Opus 5.6, or a model's full " +
            'id. Leave it out to keep the model each one has.',
        },
        effort: {
          type: 'string',
          description:
            'low, medium, high, xhigh or max, as far as the model takes it; what the person ' +
            'calls Extra is xhigh. Leave it out to keep the effort each one has.',
        },
        person_asked: {
          type: 'boolean',
          description: "True only when the person's latest message asked for this switch.",
        },
      },
    },
  });
  isOffered = true;
}

/** Whether this call is one of the sub-session tools this session offers. */
export function isSessionTool(tool: unknown): boolean {
  return isOffered && TOOLS.has(tool);
}

/** Whether the view shows the call itself: nothing else in the conversation tells of it. */
export function isShownCall(tool: unknown): boolean {
  return tool === SWITCH_TOOL;
}

interface Verdict {
  decision: string;
  rule?: string;
  hook?: string;
  plugin?: string;
  setting?: string;
  ceiling?: string;
}

/**
 * Claude Code's own ask, for a tool no rule, hook, plugin, option or organization ceiling spoke
 * to: the one the view's card (or the person's own message) stands in for.
 */
export function isDefaultAsk(verdict: Verdict, ceiling: string | undefined): boolean {
  return (
    verdict.decision === 'ask' &&
    verdict.rule === undefined &&
    verdict.hook === undefined &&
    verdict.plugin === undefined &&
    verdict.setting === undefined &&
    verdict.ceiling === undefined &&
    ceiling === undefined
  );
}

/** One line of plain text, no longer than `longest`; null when nothing is left. */
function line(value: unknown, longest: number): string | null {
  if (typeof value !== 'string') return null;
  // biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what goes.
  const flat = value.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]+/g, ' ').trim();
  return flat === '' ? null : cutText(flat, longest);
}

/** A message's text as given, unless it is empty or too long. */
function body(value: unknown): string | null {
  if (typeof value !== 'string' || value.trim() === '' || value.length > MAX_TEXT_CHARS) {
    return null;
  }
  return value;
}

function isFolder(value: string): boolean {
  return (
    value.startsWith('/') &&
    value.length <= MAX_FOLDER_CHARS &&
    // biome-ignore lint/suspicious/noControlCharactersInRegex: a path with one is refused.
    !/[\u0000-\u001f\u007f]/.test(value) &&
    !value.split('/').includes('..')
  );
}

/** The shared notes folder the app names, if it is a plain absolute path; anything else is none. */
function notesFolder(value: unknown): string | null {
  return typeof value === 'string' && isFolder(value) ? value : null;
}

function quoted(value: unknown, longest: number): string {
  return line(value, longest) ?? '';
}

interface Answer {
  decision: string;
  answers?: Record<string, unknown> | null;
  message?: string | null;
}

/**
 * The view's answer to a request it has: one HTTP call lasts 30 seconds at most. A poll that fails
 * is made again, as the card is still up. Once the bridge counts as gone, an answer it has stands;
 * without one the request is taken back, as nobody waits for it any more.
 */
async function answerOf($: EngineInterface, id: string, signal: AbortSignal): Promise<Answer> {
  let streak = freshStreak();
  while (true) {
    if (signal.aborted) {
      await call($, 'POST', `/permission/${id}/cancel`, {});
      return { decision: 'cancelled' };
    }
    try {
      const answer: Answer = await call($, 'GET', `/permission/${id}`);
      if (answer.decision !== 'pending') return answer;
      streak = freshStreak();
    } catch (error) {
      if (await pollsAgainAfter($, streak, error)) continue;
      const left = await handOver($, id).catch(() => null);
      if (left === null) throw error;
      return left;
    }
  }
}

/** Puts a call to the view and waits for its answer. */
async function askApp(
  $: EngineInterface,
  request: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Answer> {
  const opened: { id: string; decision?: string } = await call($, 'POST', '/permission', request);
  if (opened.decision && opened.decision !== 'pending') return { decision: opened.decision };
  return whileInView(answerOf($, opened.id, signal));
}

export type Reply = { result: string } | { deny: string };

function refusal(answer: Answer, fallback: string): Reply {
  return { deny: line(answer.message, MAX_REASON_CHARS) ?? fallback };
}

async function start(
  $: EngineInterface,
  input: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Reply> {
  const title = line(input.title, MAX_TITLE_CHARS);
  const prompt = body(input.prompt);
  const context = body(input.context);
  if (!title) return { deny: 'Give the sub-session a short title.' };
  if (!prompt) {
    return { deny: `Give the sub-session its task as prompt, 1 to ${MAX_TEXT_CHARS} characters.` };
  }
  if (!context) {
    return {
      deny:
        `Give the sub-session its background as context, 1 to ${MAX_TEXT_CHARS} characters: ` +
        'what to read first, the working environment and the rules this conversation follows.',
    };
  }
  if (input.folder !== undefined && (typeof input.folder !== 'string' || !isFolder(input.folder))) {
    return { deny: 'folder must be an absolute path without "..".' };
  }
  const known = agents?.words ?? [OWN_AGENT];
  const agent = known.find((word) => word === input.agent);
  if (typeof input.agent === 'string' && agent === undefined) {
    return { deny: `agent must be one this account has: ${known.join(', ')}.` };
  }
  const answer = await askApp(
    $,
    {
      kind: 'session',
      tool: START_TOOL,
      input: {
        title,
        prompt,
        context,
        worktree: input.worktree === true,
        folder: typeof input.folder === 'string' ? input.folder : null,
        isAsked: input.person_asked === true,
        ...(agents && agent ? { agent } : {}),
      },
    },
    signal,
  );
  const said = answer.answers ?? {};
  if (answer.decision === 'allow' && said.outcome === 'started') {
    const id = quoted(said.id, MAX_ID_CHARS);
    const folder = quoted(said.folder, MAX_FOLDER_CHARS);
    const where = said.worktree === true ? ', in a new git worktree of it' : '';
    const whose = line(said.agent, MAX_NAME_CHARS);
    const notes = notesFolder(said.notes);
    return {
      result:
        `Started the sub-session "${quoted(said.title, MAX_TITLE_CHARS) || title}" (id ${id}) ` +
        `${whose ? `with ${whose} ` : ''}` +
        `in ${folder}${where}. It works on its own, and the person sees it under this ` +
        'conversation. Each time it finishes a turn, a short report of its last reply comes ' +
        'back here as a message; there is no need to wait or check on it. Reach it with ' +
        'send_to_session, and see how your sub-sessions are doing with list_sessions.' +
        (notes === null
          ? ''
          : ` The shared notes folder for this group of sessions is ${notes} (outside the ` +
            'repository); the sub-session is told of it too. Read its notes there, and leave ' +
            'your own hand-over notes or large findings there instead of pasting them into ' +
            'messages.'),
    };
  }
  if (said.outcome === 'skipped') {
    return {
      result:
        `The person chose Skip: the sub-session "${title}" was not started. Do not start it ` +
        'again unless they ask for it.',
    };
  }
  if (answer.decision === 'cancelled') return { deny: 'The turn was stopped before an answer.' };
  return refusal(answer, 'The chat view could not start the sub-session.');
}

async function send(
  $: EngineInterface,
  input: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Reply> {
  const session = line(input.session, MAX_ID_CHARS + 1);
  const message = body(input.message);
  if (!session || session.length > MAX_ID_CHARS || !/^[\w-]+$/.test(session)) {
    return { deny: 'session must be an id that start_session or list_sessions gave.' };
  }
  if (!message) return { deny: `message must be 1 to ${MAX_TEXT_CHARS} characters.` };
  const answer = await askApp(
    $,
    { kind: 'session_message', tool: SEND_TOOL, input: { session, message } },
    signal,
  );
  const said = answer.answers ?? {};
  if (answer.decision !== 'allow') return refusal(answer, 'The message could not be sent.');
  const title = quoted(said.title, MAX_TITLE_CHARS);
  if (said.outcome === 'held') {
    return {
      result:
        `Held for "${title}": the two of you have gone back and forth many times with no word ` +
        'from the person, so your message waits until they let you go on. A card asks them now. ' +
        'End your turn here, and do not send it again.',
    };
  }
  return {
    result:
      said.outcome === 'delivered'
        ? `Sent to "${title}". Its reply comes back here when it finishes the turn.`
        : `Queued for "${title}": it goes in as soon as that session is free, and its reply ` +
          'comes back here when it finishes the turn.',
  };
}

type Row = Record<string, unknown>;

/** The rows the app gave, as far as they are rows, at most `most` of them. */
function rowsOf(value: unknown, most: number): Row[] {
  const isRow = (row: unknown): row is Row => typeof row === 'object' && row !== null;
  return (Array.isArray(value) ? value : []).slice(0, most).filter(isRow);
}

/** What a conversation runs on: `on Opus 5.6 with effort xhigh`; '' where nobody knows. */
function runsOn(row: Row): string {
  const model = line(row.model, MAX_NAME_CHARS);
  const effort = line(row.effort, MAX_NAME_CHARS);
  if (!model) return effort ? `with effort ${effort}` : '';
  return effort ? `on ${model} with effort ${effort}` : `on ${model}`;
}

/** One model of the menu: its name, what to call it by, and the efforts it takes. */
function modelLine(row: Row): string[] {
  const id = line(row.id, MAX_NAME_CHARS);
  if (!id) return [];
  const given = Array.isArray(row.efforts) ? row.efforts.slice(0, MAX_EFFORTS) : null;
  const efforts = given?.flatMap((effort) => line(effort, MAX_NAME_CHARS) ?? []);
  const takes = efforts?.length ? `efforts ${efforts.join(', ')}` : 'no effort to choose';
  return [`- ${id}: ${quoted(row.name, MAX_NAME_CHARS) || id}${given ? `, ${takes}` : ''}`];
}

async function list($: EngineInterface, signal: AbortSignal): Promise<Reply> {
  const answer = await askApp($, { kind: 'sessions', tool: LIST_TOOL, input: {} }, signal);
  if (answer.decision !== 'allow') return refusal(answer, 'The sub-sessions could not be listed.');
  const { sessions, own, models, notes: given, agents: standing } = answer.answers ?? {};
  const rows = rowsOf(sessions, MAX_LISTED).flatMap((row) => {
    const id = line(row.id, MAX_ID_CHARS);
    if (!id) return [];
    const whose = line(row.agent, MAX_NAME_CHARS);
    const on = runsOn(row);
    const where = quoted(row.folder, MAX_FOLDER_CHARS);
    const worktree = line(row.worktree, MAX_TITLE_CHARS);
    const switched = line(row.switch, MAX_SAID_CHARS);
    return [
      `- ${id}: "${quoted(row.title, MAX_TITLE_CHARS)}" — ${quoted(row.status, MAX_STATUS_CHARS)}` +
        `${whose ? `, with ${whose}` : ''}${on ? `, ${on}` : ''}${where ? `, in ${where}` : ''}` +
        `${worktree ? ` (worktree ${worktree})` : ''}${switched ? `; asked to switch: ${switched}` : ''}`,
    ];
  });
  const listed = [
    rows.length === 0
      ? 'This conversation has no open sub-sessions.'
      : `Open sub-sessions of this conversation:\n${rows.join('\n')}`,
  ];
  const on = rowsOf([own], 1).map(runsOn).join('');
  if (on && rows.length > 0) listed.push(`This conversation itself runs ${on}.`);
  const menu = rowsOf(models, MAX_NAMED).flatMap(modelLine);
  if (menu.length > 0 && rows.length > 0) {
    listed.push(`Models set_session_model can switch to:\n${menu.join('\n')}`);
  }
  const notes = notesFolder(given);
  if (notes !== null) {
    listed.push(
      `Shared notes folder for this group of sessions (outside the repository): ${notes}`,
    );
  }
  const whom = line(standing, MAX_ABOUT_CHARS);
  if (whom) listed.push(whom);
  return { result: listed.join('\n') };
}

const NOTHING_NAMED =
  'Not switched: name a model, an effort or both, and the sub-sessions by the ids start_session ' +
  'and list_sessions give, or leave them out for all that are open.';

/** The word given for the model or the effort; undefined for none, null for one out of bounds. */
function named(value: unknown): string | undefined | null {
  if (value === undefined || value === null) return undefined;
  const word = line(value, MAX_NAME_CHARS + 1);
  return word && word.length <= MAX_NAME_CHARS ? word : null;
}

function isId(value: unknown): value is string {
  return typeof value === 'string' && value.length <= MAX_ID_CHARS && /^[\w-]+$/.test(value);
}

/** The sub-sessions named; undefined for all that are open, null for what names none. */
function namedSessions(value: unknown): string[] | undefined | null {
  if (value === undefined || value === null) return undefined;
  if (!Array.isArray(value) || value.length === 0 || value.length > MAX_NAMED) return null;
  return value.every(isId) ? value : null;
}

/** The app's words for a sub-session whose model was switched, or is to be. */
const MODEL_CHANGES = /^(?:[a-z][a-z, ]*; )?model (?:(?!: ).)+: (?:switched|waits)(?:;|$)/;
/** The same of its effort; Claude Code keeps `max` for the session alone. */
const EFFORT_CHANGES = /(?:^|; )effort (?!max:)\S+: (?:switched|waits)$/;

/** What Claude is to know, and to tell the person, of a switch that took or is to come. */
function switchNotes(came: readonly string[], isWaiting: boolean): string {
  const kept = [
    ...(came.some((words) => MODEL_CHANGES.test(words)) ? ['the model'] : []),
    ...(came.some((words) => EFFORT_CHANGES.test(words)) ? ['the effort'] : []),
  ].join(' and ');
  const notes = [
    ...(isWaiting
      ? [
          'What waits is switched when that session next has nothing to do, before its next turn; ' +
            'list_sessions shows how it went, and one that fails is said in its next report.',
        ]
      : []),
    ...(kept
      ? [
          `Claude Code keeps ${kept} it was switched to as the default for new conversations of ` +
            'this account too: say so to the person.',
        ]
      : []),
  ];
  return notes.join(' ');
}

async function switchModel(
  $: EngineInterface,
  input: Record<string, unknown>,
  signal: AbortSignal,
): Promise<Reply> {
  const sessions = namedSessions(input.sessions);
  const [model, effort] = [named(input.model), named(input.effort)];
  if (sessions === null || model === null || effort === null || !(model || effort)) {
    return { deny: NOTHING_NAMED };
  }
  const isAsked = input.person_asked === true;
  const answer = await askApp(
    $,
    { kind: 'session_model', tool: SWITCH_TOOL, input: { sessions, model, effort, isAsked } },
    signal,
  );
  if (answer.decision === 'cancelled') {
    return {
      deny:
        'The turn was stopped before every sub-session had answered: those that were asked ' +
        'switch all the same. list_sessions shows how it went.',
    };
  }
  if (answer.decision !== 'allow') {
    return refusal(answer, 'Not switched: the chat view could not reach the sub-sessions.');
  }
  const { sessions: switched, isWaiting } = answer.answers ?? {};
  const rows = rowsOf(switched, MAX_NAMED).flatMap((row) => {
    const id = line(row.id, MAX_ID_CHARS);
    const came = line(row.said, MAX_SAID_CHARS);
    return id && came ? [{ id, title: quoted(row.title, MAX_TITLE_CHARS), came }] : [];
  });
  const lines = rows.map(({ id, title, came }) => `- ${id}: "${title}" — ${came}`).join('\n');
  const notes = switchNotes(
    rows.map(({ came }) => came),
    isWaiting === true,
  );
  return { result: `${lines}${notes ? `\n\n${notes}` : ''}` };
}

/** Answers a call of one of the sub-session tools. A subagent may only list them. */
export async function answerSessionCall(
  $: EngineInterface,
  tool: unknown,
  input: Record<string, unknown>,
  agent: unknown,
  signal: AbortSignal,
): Promise<Reply> {
  if (agent !== undefined && tool !== LIST_TOOL) {
    return {
      deny:
        tool === SWITCH_TOOL
          ? 'Not switched: only the main conversation can switch its sub-sessions.'
          : 'Only the main conversation can start or reach sub-sessions.',
    };
  }
  try {
    if (tool === LIST_TOOL) return await list($, signal);
    if (tool === SWITCH_TOOL) return await switchModel($, input, signal);
    return tool === START_TOOL ? await start($, input, signal) : await send($, input, signal);
  } catch {
    return { deny: 'The Claude Manager chat view could not be reached.' };
  }
}
