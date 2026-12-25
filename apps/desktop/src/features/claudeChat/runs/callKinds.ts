// What a call is, for telling which ones next to each other are more of the same: the family that
// shares a line, and what must never be folded away.
import type { ToolItem } from '../chatModel';
import { crewToolOf, isCrewCard } from '../crew/crewTools';
import { pastTeamTool } from '../crew/pastTeam';
import { isSwitchCall } from '../subSession/switchCall';
import { isFailed, isHeldBack, isRefused, isStopped, isTurnedDown } from '../toolActivity';
import { isReadOnlyTool } from '../toolSummary';
import { isCommand, isEndUntold, isLeftRunning, isOnHost, wasMoved } from '../tools/hostCommand';
import { field, shellOf } from './commandWords';
import type { ShellLook, ShellRisk } from './shellTables';
import { toolRisk } from './toolRisk';

export type LookKind = ShellLook | 'web' | 'page';
/** Why a call always has a line of its own. */
export type AloneReason = ShellRisk;

export type CallKind =
  /**
   * It only looks: files, searches, git's records, the web. `onHost`: on the computer itself, not
   * in the account's own Linux; the two never share a line.
   */
  | { family: 'look'; look: LookKind; files: readonly string[]; onHost: boolean }
  | { family: 'edit'; paths: readonly string[]; isNew: boolean; onHost: boolean }
  /** `about`: what its script says it is for. */
  | { family: 'command'; name: string; rest: string; about: string; onHost: boolean }
  /** A command started in the background or moved there, or a look at how one is doing. */
  | { family: 'follow'; starts: string | null; job: string | null; onHost: boolean }
  /** 駕駛員's smaller crew calls, and those from before crews. */
  | { family: 'crew' }
  /** Another tool, more of it when it is the very same one. */
  | { family: 'tool'; name: string }
  /** `command` is the part of a shell command that gives the reason. */
  | { family: 'alone'; reason: AloneReason; command: string | null }
  | { family: 'refused' }
  /** The person, or a rule in their stead, turned it down: what it would have done. */
  | { family: 'turnedDown'; would: 'run'; name: string; rest: string }
  | { family: 'turnedDown'; would: 'edit'; file: string }
  | { family: 'turnedDown'; would: 'use'; name: string }
  /** A command that never ran: a hook turned it away. */
  | { family: 'heldBack' };

const HOST_TOOL = /^mcp__host__(.+)$/;
const EDITORS = new Set(['Edit', 'MultiEdit', 'NotebookEdit', 'Write']);
const FOLLOWERS = new Set(['job_read', 'job_list', 'build_queue']);
/** Crew calls that stop, move or ask something: each is told by itself, as those with a card are. */
const CREW_DECIDES = new Set(['stop', 'close', 'move', 'ask_user', 'apply_lineup', 'unknown']);

function commandKind(tool: ToolItem): CallKind {
  const { risk, risky, look, files, edits, name, rest, about } = shellOf(tool);
  if (risk) return { family: 'alone', reason: risk, command: risky || null };
  const onHost = isOnHost(tool);
  if (edits.length > 0) return { family: 'edit', paths: edits, isNew: false, onHost };
  if (look) return { family: 'look', look, files, onHost };
  return { family: 'command', name, rest, about: about?.words ?? '', onHost };
}

/** One that went on in the background keeps its own line, also once it is over: lines never merge. */
function startKind(tool: ToolItem): CallKind {
  const { risk, risky, name: starts } = shellOf(tool);
  if (risk) return { family: 'alone', reason: risk, command: risky || null };
  return { family: 'follow', starts, job: startedJob(tool), onHost: isOnHost(tool) };
}

function hostKind(tool: ToolItem, name: string): CallKind {
  if (name === 'run' && !wasMoved(tool)) return commandKind(tool);
  if (name === 'run' || name === 'job_start') return startKind(tool);
  if (FOLLOWERS.has(name)) {
    const job = field(tool.input, 'job') || null;
    return { family: 'follow', starts: null, job, onHost: true };
  }
  return toolKind(tool);
}

function toolKind({ tool }: ToolItem): CallKind {
  const reason = toolRisk(tool);
  return reason ? { family: 'alone', reason, command: null } : { family: 'tool', name: tool };
}

/** Never in one line with those that did run, so it is not taken for one of them. */
function turnedDownKind(tool: ToolItem): CallKind {
  const { name, rest } = shellOf(tool);
  if (name && isCommand(tool)) return { family: 'turnedDown', would: 'run', name, rest };
  const file = EDITORS.has(tool.tool) ? field(tool.input, 'file_path') : '';
  if (file) return { family: 'turnedDown', would: 'edit', file };
  return { family: 'turnedDown', would: 'use', name: tool.tool };
}

const LOOKS: Readonly<Record<string, LookKind>> = {
  Read: 'read',
  Grep: 'search',
  Glob: 'search',
  WebSearch: 'web',
  WebFetch: 'page',
};

export function callKind(tool: ToolItem): CallKind {
  if (isTurnedDown(tool)) return turnedDownKind(tool);
  if (isReadOnlyTool(tool.tool)) {
    const path = field(tool.input, 'file_path');
    const look = LOOKS[tool.tool] ?? 'other';
    return { family: 'look', look, files: path ? [path] : [], onHost: false };
  }
  if (isRefused(tool)) return { family: 'refused' };
  if (EDITORS.has(tool.tool)) {
    // What a file is given may be too long to be kept; the CLI's own patch names it then.
    const patched = tool.detail?.kind === 'patch' ? tool.detail.path : '';
    const path = field(tool.input, 'file_path') || field(tool.input, 'notebook_path') || patched;
    const isNew = tool.tool === 'Write';
    return { family: 'edit', paths: path ? [path] : [], isNew, onHost: false };
  }
  if (isHeldBack(tool)) return { family: 'heldBack' };
  if (tool.tool === 'Bash') return wasMoved(tool) ? startKind(tool) : commandKind(tool);
  if (pastTeamTool(tool.tool) !== null) return { family: 'crew' };
  const crew = crewToolOf(tool.tool);
  if (crew !== null) {
    return CREW_DECIDES.has(crew) || isCrewCard(crew, tool.input)
      ? { family: 'alone', reason: 'decides', command: null }
      : { family: 'crew' };
  }
  // It changes what each sub-session costs from then on.
  if (isSwitchCall(tool.tool)) return { family: 'alone', reason: 'decides', command: null };
  const host = HOST_TOOL.exec(tool.tool)?.[1];
  return host ? hostKind(tool, host) : toolKind(tool);
}

/** The id the job a `job_start` began goes by, in its own answer. */
export function startedJob(tool: ToolItem): string | null {
  if (tool.tool !== 'mcp__host__job_start') return null;
  return /^started job (\S+)/.exec(tool.output)?.[1] ?? null;
}

/** `ended`: it is over, and nobody says how. */
export type CallEnd = 'done' | 'failed' | 'stopped' | 'interrupted' | 'ended' | 'turnedDown';

/** How a call ended; null while it runs, when it was left running, and when it never ran. */
export function callEnd(tool: ToolItem): CallEnd | null {
  if (tool.state === 'running' || isLeftRunning(tool) || isHeldBack(tool)) return null;
  if (isTurnedDown(tool)) return 'turnedDown';
  if (isFailed(tool)) return 'failed';
  if (isStopped(tool)) return 'stopped';
  if (isEndUntold(tool)) return 'ended';
  return tool.detail?.kind === 'bash' && tool.detail.isInterrupted ? 'interrupted' : 'done';
}
