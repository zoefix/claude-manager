import type { TFunction } from 'i18next';
import type { ToolChild } from './chatModel';
import { crewToolOf } from './crew/crewTools';
import { crewStepTitle } from './crew/crewWords';
import { memberCallTitle } from './crew/memberCalls';
import { pastTeamTitle, pastTeamTool } from './crew/pastTeam';
import { type DiffLine, type DiffStats, diffStats, lineDiff } from './lineDiff';
import { commandTitle, stageOf } from './runs/commandWords';
import { hasSwitchedNone, isSwitchCall, isSwitchCutShort } from './subSession/switchCall';
import { switchSentence } from './subSession/switchWords';
import { type ToolVerb, toolLabel, toolTarget, toolVerb } from './toolSummary';
import { hasFailedOnHost, isCommand, isOnHost, wasStoppedOnHost } from './tools/hostCommand';
import { hostJobTitle, hostLookTitle } from './tools/hostJobCalls';
import { subSessionCallTitle } from './tools/subSessionCalls';
import { turnedDownTitle } from './tools/turnedDown';

const MAX_PARAM_CHARS = 2000;

function record(input: unknown): Record<string, unknown> {
  return typeof input === 'object' && input !== null && !Array.isArray(input)
    ? (input as Record<string, unknown>)
    : {};
}

function description(input: unknown): string | null {
  const value = record(input).description;
  return typeof value === 'string' && value.trim() ? value.trim() : null;
}

/** A call the worktree's isolation refused: an explanation in the view, not a failure. */
export function isRefused(item: ToolChild): boolean {
  return item.blocked === 'worktree';
}

/**
 * A command turned away before it ran, as Codex tells of one: why, and nothing of the command
 * itself. A reason of ours names it in its first line.
 */
export function isHeldBack({ tool, state, input, output }: ToolChild): boolean {
  return tool === 'Bash' && state === 'stopped' && input === undefined && output !== '';
}

/**
 * A call the person, or a rule in their stead, turned down: it never ran. One a hook turned away is
 * none of these: it says why, and not which command it was.
 */
export function isTurnedDown(item: ToolChild): boolean {
  return item.isRefused === true && !isHeldBack(item);
}

/** Nothing in the group got through: its line says why, not what the calls would have done. */
export function isAllRefused(tools: readonly ToolChild[]): boolean {
  return tools.length > 0 && tools.every(isRefused);
}

/**
 * A call that ended in an error or that the person refused, whose command failed on the computer,
 * or that switched none of the sub-sessions; not one the worktree refused.
 */
export function isFailed(item: ToolChild): boolean {
  if (item.state === 'error') return !isRefused(item) && !isSwitchCutShort(item);
  return hasFailedOnHost(item) || hasSwitchedNone(item);
}

/** A call cut short, or one that asked after a job on the computer that was. */
export function isStopped(item: ToolChild): boolean {
  if (item.state === 'stopped') return !isHeldBack(item) && !isTurnedDown(item);
  return wasStoppedOnHost(item) || isSwitchCutShort(item);
}

/** Calls that did nothing when they failed: no file was created, edited or read. */
function isUndoneWhenFailed(verb: ToolVerb): verb is 'write' | 'edit' | 'read' {
  return verb === 'write' || verb === 'edit' || verb === 'read';
}

/** One call in a line: the command's own description, or 讀取了 zoom.png. Live is what runs now. */
export function toolTitle(item: ToolChild, isLive: boolean, t: TFunction): string {
  if (isTurnedDown(item)) return turnedDownTitle(item, t);
  if (crewToolOf(item.tool)) return crewStepTitle(item, isLive, t);
  if (pastTeamTool(item.tool)) return pastTeamTitle(item, t);
  if (isSwitchCall(item.tool)) return switchSentence(item, isLive, t);
  const told =
    memberCallTitle(item, isLive, t) ??
    subSessionCallTitle(item, isLive, t) ??
    hostJobTitle(item, isLive, t) ??
    hostLookTitle(item, isLive, t);
  if (told) return told;
  // Finished, these two are a row of the conversation; only a running one has a line to name.
  if (isLive && item.tool === 'EnterWorktree') return t('chat.worktree.row.entering');
  if (isLive && item.tool === 'ExitWorktree') return t('chat.worktree.row.leaving');
  if (isHeldBack(item)) return t('chat.runs.heldBack');
  const own = description(item.input);
  if (own && (item.tool === 'Bash' || item.tool === 'Agent' || item.tool === 'Task')) return own;
  const ran = isCommand(item) && commandTitle(item, stageOf(item, isLive), isOnHost(item), t);
  if (ran) return ran;
  const verb = toolVerb(item.tool);
  const target = toolTarget(item.input).short;
  if (verb === 'use' || !target) {
    return t(isLive ? 'chat.live.use' : 'chat.done.use', { name: toolLabel(item.tool) });
  }
  if (isLive) return t(`chat.live.${verb}`, { target });
  if (isFailed(item) && isUndoneWhenFailed(verb)) return t(`chat.notDone.${verb}`, { target });
  return t(`chat.done.${verb}`, { target });
}

export interface InputDiff {
  path: string | null;
  lines: readonly DiffLine[];
  stats: DiffStats;
}

/** The change an edit or a new file makes, read from what the tool was asked to do. */
export function inputDiff(tool: string, input: unknown): InputDiff | null {
  const { file_path: file, old_string: before, new_string: after, content, edits } = record(input);
  const path = typeof file === 'string' ? file : null;
  let lines: DiffLine[] | null = null;
  if (tool === 'Edit' && typeof before === 'string' && typeof after === 'string') {
    lines = lineDiff(before, after);
  } else if (tool === 'MultiEdit' && Array.isArray(edits)) {
    lines = edits.flatMap((edit) => {
      const { old_string: from, new_string: to } = record(edit);
      return typeof from === 'string' && typeof to === 'string' ? lineDiff(from, to) : [];
    });
  } else if (tool === 'Write' && typeof content === 'string') {
    lines = lineDiff('', content);
  }
  return lines && { path, lines, stats: diffStats(lines) };
}

export interface ParamRow {
  key: string;
  value: string;
  isProse: boolean;
}

function looksLikeProse(value: string): boolean {
  return /\s/.test(value.trim()) && !/[{}();=|<>$]|^[./~]/.test(value);
}

export function paramRows(input: unknown): readonly ParamRow[] {
  return Object.entries(record(input)).map(([key, value]) => {
    const text = typeof value === 'string' ? value : (JSON.stringify(value) ?? String(value));
    return {
      key,
      value: text.length > MAX_PARAM_CHARS ? `${text.slice(0, MAX_PARAM_CHARS)}…` : text,
      isProse: typeof value === 'string' && looksLikeProse(value),
    };
  });
}

/**
 * What a permission card shows when there is no change to draw, whole: the plugin already bounds
 * the input, and the card's box scrolls.
 */
export function permissionDetail(input: unknown): string | null {
  const { command, file_path: file, url, path } = record(input);
  for (const value of [command, file, url, path]) {
    if (typeof value === 'string' && value) return value;
  }
  if (input === undefined || input === null) return null;
  return JSON.stringify(input, null, 2) ?? null;
}
