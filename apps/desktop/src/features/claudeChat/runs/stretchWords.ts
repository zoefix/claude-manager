// What a line of more of the same says. Its words stay as they are while more calls join, so only
// numbers move: what is being done now, and what came of it, stand beside them.
import type { TFunction } from 'i18next';
import { baseName } from '@/lib/paths';
import { closeUp, tightenPunctuation } from '@/lib/quotes';
import type { ToolItem } from '../chatModel';
import { crewToolOf, leavesMessage, tasksOfCall } from '../crew/crewTools';
import type { TitleOfTask } from '../crew/crewWords';
import { memberCallPhrases, memberCallTitle } from '../crew/memberCalls';
import type { DiffStats } from '../lineDiff';
import { isSwitchCall } from '../subSession/switchCall';
import { switchNote } from '../subSession/switchWords';
import { inputDiff, isFailed, toolTitle } from '../toolActivity';
import { toolLabel, toolTarget } from '../toolSummary';
import { type FileDiff, toolFileDiff } from '../tools/diffModel';
import { hostJobState, isAnswerLost, isCommand } from '../tools/hostCommand';
import { hostJobGiven, hostJobTitle } from '../tools/hostJobCalls';
import {
  subSessionCallPhrases,
  subSessionCallTitle,
  subSessionMessage,
} from '../tools/subSessionCalls';
import { isNamedTool } from '../tools/turnedDown';
import type { CallKind } from './callKinds';
import {
  aboutSentence,
  commandSentence,
  commandTitle,
  field,
  shellOf,
  stageOf,
} from './commandWords';
import { crewPhrases, crewTitle, editPhrases, kindsOf, lookPhrases, phrased } from './phrases';
import { firstLine, lastLine, resultLine } from './resultLine';
import { isJobGoing, type JobNames, type Stretch } from './stretches';
import { turnedDownFiles, turnedDownLine } from './turnedDownLine';
import { unique } from './unique';

const MAX_NAMES = 6;
const MAX_COMMANDS = 3;
const MAX_GIVEN_CHARS = 200;
/** No more is kept of a text a tool is given, and a new file is known by nothing else. */
const MAX_KEPT_BYTES = 16 * 1024;
const encoder = new TextEncoder();

/** `git push --force`, `-f`, `+main`: it takes the place of what others may have. */
const FORCED = /\s(?:--force\S*|-[a-zA-Z]*f[a-zA-Z]*|\+\S+)(?=\s|$)/;

/** What a call acts on, in one short line: a file's name, a search, a command's own work. */
const targetOf = (tool: ToolItem) =>
  isCommand(tool) ? shellOf(tool).line : toolTarget(tool.input).short;

/** What a tool was given, in a few words: what it acts on, else the first thing said to it. */
function givenTo(tool: ToolItem): string {
  const said = subSessionMessage(tool) ?? hostJobGiven(tool);
  if (said !== null) return said;
  const target = targetOf(tool);
  if (target) return target;
  const { input } = tool;
  const values: unknown[] = typeof input === 'object' && input !== null ? Object.values(input) : [];
  const first = values.find((value) => typeof value === 'number' || typeof value === 'string');
  return (
    String(first ?? '')
      .trim()
      .split('\n')[0] ?? ''
  ).slice(0, MAX_GIVEN_CHARS);
}

/** A member's own call, or one for a sub-session, in plain words; null for any other. */
const plainTitle = (tool: ToolItem, isLive: boolean, t: TFunction) =>
  memberCallTitle(tool, isLive, t) ?? subSessionCallTitle(tool, isLive, t);

function listTitle(tools: readonly ToolItem[], t: TFunction): string {
  const isQueue = tools.every((tool) => tool.tool.endsWith('build_queue'));
  return t(isQueue ? 'chat.runs.queue' : 'chat.runs.jobList');
}

/** A background command: under way, left to itself, or over; else what is waited for. */
function followTitle(stretch: Stretch, isActive: boolean, t: TFunction): string {
  const kinds = kindsOf(stretch.kinds, 'follow');
  const started = unique(kinds.flatMap((kind) => kind.starts ?? []));
  const [first] = started;
  if (first) {
    const stage = isActive ? 'running' : isJobGoing(stretch) ? 'started' : 'ran';
    const onHost = kinds[0]?.onHost !== false;
    const [starting, another] = stretch.tools.filter((tool) => isCommand(tool));
    const about = starting && !another ? shellOf(starting).about : null;
    if (about) return aboutSentence(about, stage, onHost, t);
    if (started.length === 1) return commandSentence(first, stage, onHost, t);
    const several = t('chat.runs.jobs', { count: started.length });
    return closeUp(commandSentence(several, stage, onHost, t), several);
  }
  const jobs = unique(kinds.flatMap((kind) => kind.job ?? []));
  const [job = ''] = jobs;
  if (jobs.length === 0) return listTitle(stretch.tools, t);
  const waited = (what: string) => t(isActive ? 'chat.runs.waiting' : 'chat.runs.waited', { what });
  const name = jobs.length === 1 ? stretch.jobs.get(job) : undefined;
  if (name) return waited(name);
  const some =
    jobs.length > 1 ? t('chat.runs.jobs', { count: jobs.length }) : t('chat.runs.someJob');
  return closeUp(waited(some), some);
}

/** One call in a line of its own; a command on the computer says what it ran. */
export function callTitle(
  tool: ToolItem,
  kind: CallKind,
  t: TFunction,
  titleOf?: TitleOfTask,
  jobs?: JobNames,
): string {
  const isLive = tool.state === 'running';
  if (kind.family === 'turnedDown') return toolTitle(tool, isLive, t);
  if (kind.family === 'crew' || crewToolOf(tool.tool)) return crewTitle(tool, isLive, t, titleOf);
  return hostJobTitle(tool, isLive, t, jobs) ?? toolTitle(tool, isLive, t);
}

/** What the whole line did; the same words however many calls it holds. */
export function stretchTitle(
  stretch: Stretch,
  t: TFunction,
  titleOf?: TitleOfTask,
  isActive = false,
): string {
  const { kinds, tools } = stretch;
  const [tool] = tools;
  const [kind] = kinds;
  if (!tool || !kind) return '';
  switch (kind.family) {
    case 'look':
    case 'edit': {
      const isLook = kind.family === 'look';
      const what = phrased(isLook ? lookPhrases(stretch, t) : editPhrases(stretch, t), t);
      return kind.onHost ? closeUp(t('chat.runs.onHost', { what }), what) : what;
    }
    case 'command':
      return kind.onHost
        ? t('chat.runs.ranOnHost', { what: kind.name })
        : t('chat.done.run', { target: kind.name });
    case 'follow':
      return followTitle(stretch, isActive, t);
    case 'crew':
      return tightenPunctuation(phrased(crewPhrases(tools, t, titleOf), t));
    case 'tool': {
      const plain = memberCallPhrases(tools, t) ?? subSessionCallPhrases(tools, t);
      if (plain) return tightenPunctuation(phrased(plain, t));
      return t('chat.done.use', { name: toolLabel(kind.name) });
    }
    case 'alone':
    case 'refused':
    case 'heldBack':
      return callTitle(tool, kind, t, titleOf, stretch.jobs);
    case 'turnedDown':
      return turnedDownLine(stretch, t);
  }
}

const isOnlyRead = (stretch: Stretch) =>
  kindsOf(stretch.kinds, 'look').every((kind) => kind.look === 'read');

/** How often, where the words themselves do not say. */
export function stretchCount(stretch: Stretch, t: TFunction): string | null {
  const count = stretch.tools.length;
  if (count < 2) return null;
  switch (stretch.family) {
    case 'look': {
      // 「讀取了 x.ts」 three times over: only then do the words leave the number out.
      const files = unique(kindsOf(stretch.kinds, 'look').flatMap((kind) => kind.files));
      const isOneFile = files.length === 1 && isOnlyRead(stretch);
      return isOneFile ? t('chat.runs.times', { count }) : null;
    }
    case 'crew':
    case 'refused':
      return null;
    case 'follow': {
      const looks = kindsOf(stretch.kinds, 'follow').filter((kind) => kind.starts === null).length;
      return looks > 0 ? t('chat.runs.looked', { count: looks }) : null;
    }
    case 'turnedDown':
      return turnedDownFiles(stretch).length > 1 ? null : t('chat.runs.times', { count });
    default:
      return t('chat.runs.times', { count });
  }
}

export interface Detail {
  text: string;
  /** Said by a program, or to one, in its own letters. */
  isCode: boolean;
  isBad: boolean;
}

export const NO_DETAIL: Detail = { text: '', isCode: false, isBad: false };
const named = (text: string): Detail => ({ text, isCode: false, isBad: false });
const coded = (text: string, isBad = false): Detail => ({ text, isCode: true, isBad });
const listed = (names: readonly string[], t: TFunction) =>
  names.slice(0, MAX_NAMES).join(t('chat.tools.join'));

/** But for the ones its words name already. */
const unsaid = (names: readonly string[], title: string) =>
  names.filter((name) => !title.includes(name));

/** The files it changed that its words do not name. */
function editedNames(stretch: Stretch, title: string, t: TFunction): string {
  const names = unique(kindsOf(stretch.kinds, 'edit').flatMap((kind) => kind.paths.map(baseName)));
  return listed(unsaid(names, title), t);
}

/** What it looked at: files and sites by name, else what it searched for or asked git. */
function lookedAt(stretch: Stretch, t: TFunction): Detail {
  const targets = (isWanted: (kind: CallKind, tool: ToolItem) => boolean) =>
    stretch.tools.flatMap((tool, at) => {
      const kind = stretch.kinds[at];
      return kind && isWanted(kind, tool) ? [targetOf(tool)] : [];
    });
  const files = kindsOf(stretch.kinds, 'look').flatMap((kind) => kind.files.map(baseName));
  const pages = targets((kind) => kind.family === 'look' && kind.look === 'page');
  const seen = unique([...files, ...pages]);
  const names = unsaid(seen, phrased(lookPhrases(stretch, t), t));
  if (names.length > 0) return named(listed(names, t));
  const [query] = targets(
    (kind, tool) => kind.family === 'look' && (kind.look === 'web' || tool.tool === 'Grep'),
  );
  if (query) return named(query);
  if (seen.length > 0 && !isOnlyRead(stretch)) return NO_DETAIL;
  const commands = targets((_, tool) => isCommand(tool));
  return coded(unique(commands).slice(0, MAX_COMMANDS).join(' · '));
}

/** How far a background command has come: the last thing it wrote, or how it ended. */
function followed({ tools }: Stretch): Detail {
  const heard = tools.filter((tool) =>
    tool.isBack ? !isAnswerLost(tool) : hostJobState(tool) !== null,
  );
  const last = heard.at(-1);
  const isGoing = last !== undefined && hostJobState(last) === 'running';
  for (const tool of heard.toReversed()) {
    // Looks speak of one job, whose last word says how it went; a moved command is its own.
    const isBad = isFailed(tool.isBack || !last ? tool : last);
    const text = isGoing ? lastLine(tool.output) : resultLine(tool.output, isBad);
    if (text) return coded(text, isBad);
  }
  // Nothing came of it yet, or nothing it wrote was kept: what Claude said it is for.
  const [only] = tools;
  return only && tools.length === 1 ? named(field(only.input, 'description')) : NO_DETAIL;
}

/** What the call that runs now is at: only what sets it apart from the ones before it. */
function doing(stretch: Stretch, tool: ToolItem, t: TFunction, titleOf?: TitleOfTask): Detail {
  const plain = plainTitle(tool, true, t);
  if (plain) return named(plain);
  const kind = stretch.kinds[stretch.tools.indexOf(tool)];
  switch (kind?.family) {
    case 'command': {
      const said = field(tool.input, 'description') || kind.about;
      return said ? named(said) : coded(kind.rest);
    }
    case 'follow':
      return followed(stretch);
    case 'edit':
      return named(listed(kind.paths.map(baseName), t));
    case 'crew':
      return named(crewTitle(tool, true, t, titleOf));
    case 'look':
    case 'tool':
      return isCommand(tool) ? coded(givenTo(tool)) : named(givenTo(tool));
    default:
      return NO_DETAIL;
  }
}

/** A message by its words, several by who got them, tasks looked at by title. */
function crewDetail(stretch: Stretch, t: TFunction, titleOf?: TitleOfTask): Detail {
  const sent = stretch.tools.filter(
    (tool) => crewToolOf(tool.tool) === 'send' && !leavesMessage(tool) && tool.state !== 'error',
  );
  const [only] = sent;
  if (only && sent.length === 1) return named(field(only.input, 'text').split('\n')[0] ?? '');
  const about =
    sent.length > 0 ? sent : stretch.tools.filter((tool) => crewToolOf(tool.tool) === 'read');
  const titles = unique(about.flatMap(tasksOfCall)).flatMap((task) => titleOf?.(task) ?? []);
  return titles.length > 1 ? named(listed(titles, t)) : NO_DETAIL;
}

/** Beside the words: what the line is at while it runs, and what came of it after. */
export function stretchDetail(stretch: Stretch, t: TFunction, titleOf?: TitleOfTask): Detail {
  const running = stretch.tools.findLast((tool) => tool.state === 'running');
  if (running && stretch.tools.length > 1) return doing(stretch, running, t, titleOf);
  const last = stretch.tools.at(-1);
  const kind = stretch.kinds.at(-1);
  if (!last || !kind) return NO_DETAIL;
  const isBad = isFailed(last);
  switch (kind.family) {
    case 'look':
      return lookedAt(stretch, t);
    case 'edit':
      return named(editedNames(stretch, phrased(editPhrases(stretch, t), t), t));
    case 'follow':
      return followed(stretch);
    case 'crew':
      return crewDetail(stretch, t, titleOf);
    case 'command': {
      // One that says nothing is told by what it was given last.
      const result = resultLine(last.output, isBad);
      if (result) return coded(result, isBad);
      return kind.about ? named(kind.about) : coded(kind.rest);
    }
    case 'tool':
      // What these answer is for Claude, ids and all; their words say it to the person.
      if (!isBad && subSessionCallTitle(last, false, t)) return NO_DETAIL;
      return coded(resultLine(last.output, isBad), isBad);
    case 'turnedDown': {
      const files = turnedDownFiles(stretch);
      if (files.length > 1) return named(listed(files, t));
      return kind.would === 'run' ? coded(kind.rest) : NO_DETAIL;
    }
    case 'heldBack':
      return coded(firstLine(last.output));
    default:
      return NO_DETAIL;
  }
}

const withoutQuotes = (text: string) => text.replace(/["']/g, '');

/** Of a call told in Claude's own words, what it really runs; of a tool, what it was given. */
function reasonBeside(tool: ToolItem, kind: CallKind | undefined, title: string): Detail {
  if (kind?.family !== 'alone') return NO_DETAIL;
  if (!isCommand(tool)) {
    const given = crewToolOf(tool.tool) ? '' : givenTo(tool);
    return title.includes(given) ? NO_DETAIL : named(given);
  }
  const command = kind.command ?? '';
  // Of a commit or a push, that it was one is enough; a forced one and anything else is told whole.
  const isPlain = kind.reason === 'publish' && !FORCED.test(command);
  const needed = isPlain ? [command.split(' ').slice(0, 2).join(' ')] : command.split(' · ');
  // What a script says it is for is not what it runs.
  const said = withoutQuotes(title.replace(shellOf(tool).about?.words ?? '', ''));
  return needed.every((part) => said.includes(withoutQuotes(part))) ? NO_DETAIL : coded(command);
}

/** Beside a call of its own: why it is one, which files it changed, why it failed. */
export function singleDetail(
  stretch: Stretch,
  title: string,
  t: TFunction,
  titleOf?: TitleOfTask,
): Detail {
  const [tool] = stretch.tools;
  if (!tool) return NO_DETAIL;
  if (isSwitchCall(tool.tool)) return { ...NO_DETAIL, ...switchNote(tool, t) };
  const reason = reasonBeside(tool, stretch.kinds[0], title);
  if (reason.text) return reason;
  if (stretch.family === 'edit') return named(editedNames(stretch, title, t));
  const detail = stretchDetail(stretch, t, titleOf);
  const isAlways = stretch.family === 'follow' || stretch.family === 'heldBack';
  return detail.isBad || isAlways ? detail : NO_DETAIL;
}

function firstNewLine(tool: ToolItem): string {
  const diff = inputDiff(tool.tool, tool.input);
  const line = diff?.lines.find((each) => each.kind === 'add' && each.text.trim() !== '');
  return line?.text.trim() ?? '';
}

/** One call inside an open line: only what the words above it do not say already. */
export function innerTitle(
  stretch: Stretch,
  at: number,
  t: TFunction,
  titleOf?: TitleOfTask,
): string {
  const tool = stretch.tools[at];
  const kind = stretch.kinds[at];
  if (!tool || !kind) return '';
  const isSame = (rest: (each: CallKind) => string) => unique(stretch.kinds.map(rest)).length === 1;
  switch (kind.family) {
    case 'command': {
      const said = field(tool.input, 'description');
      if (said) return said;
      const given = (each: CallKind) => (each.family === 'command' ? each.about || each.rest : '');
      const own = given(kind);
      // The same command over: what came of each is what tells them apart.
      const result = own && !isSame(given) ? '' : resultLine(tool.output, isFailed(tool));
      return result || own || kind.name;
    }
    case 'follow':
      if (kind.starts) {
        return commandTitle(tool, stageOf(tool, false), false, t);
      }
      if (tool.state === 'running') return t('chat.runs.looking');
      if (kind.job === null) return listTitle([tool], t);
      return lastLine(tool.output) || t('chat.runs.looked', { count: 1 });
    case 'edit': {
      const line = firstNewLine(tool);
      const name = listed(kind.paths.map(baseName), t);
      const isOneFile = isSame((each) => (each.family === 'edit' ? each.paths.join('\n') : ''));
      if (!line || !name) return line || name;
      return isOneFile ? line : t('chat.runs.inFile', { name, line });
    }
    case 'tool': {
      const plain = plainTitle(tool, tool.state === 'running', t);
      return plain ?? (givenTo(tool) || toolLabel(kind.name));
    }
    case 'turnedDown': {
      if (kind.would === 'run') return kind.rest || kind.name;
      const isOneFile = turnedDownFiles(stretch).length === 1;
      if (kind.would === 'edit') return (isOneFile && firstNewLine(tool)) || baseName(kind.file);
      return (isNamedTool(kind.name) && givenTo(tool)) || callTitle(tool, kind, t);
    }
    case 'heldBack':
      return firstLine(tool.output);
    default:
      return callTitle(tool, kind, t, titleOf);
  }
}

/** Whether a diff has every line of its change: a long patch is cut, and so is a long new file. */
function isWhole({ input, detail }: ToolItem, { cutLines }: FileDiff): boolean {
  if (cutLines > 0) return false;
  if (detail?.kind === 'patch' && detail.hunks.length > 0) return true;
  // It is cut before a character that would not fit whole, so up to three bytes early.
  return encoder.encode(field(input, 'content')).length < MAX_KEPT_BYTES - 3;
}

/** All the changes of a line that changed files; null where one of them does not tell its own. */
export function stretchStats({ family, tools }: Stretch): DiffStats | null {
  if (family !== 'edit') return null;
  let added = 0;
  let removed = 0;
  for (const tool of tools) {
    if (isFailed(tool)) continue;
    const diff = toolFileDiff(tool);
    // `sed -i`, a notebook: what the others changed would pass for all of it.
    if (!diff || !isWhole(tool, diff)) return null;
    if (tool.state === 'stopped') continue;
    added += diff.stats.added;
    removed += diff.stats.removed;
  }
  return added + removed > 0 ? { added, removed } : null;
}
