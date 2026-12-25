// Git worktrees as the chat view knows them: what a tab's agent starts in, what the bridge reports
// about a folder's repository, and where a running session is.
import type { Provider } from '@/ipc/types';
import { nameProblem } from './worktreeName';

export type WorktreeBase = 'fresh' | 'head';

/** What a tab's agent starts with. `setsBase`: pass `worktree.baseRef`; `isExisting`: the name was a listed worktree's. */
export interface WorktreeLaunch {
  name: string | null;
  base: WorktreeBase;
  setsBase: boolean;
  isExisting: boolean;
}

export type RepoState = 'ready' | 'not_repository' | 'no_commits' | 'no_git';

export interface RepoInfo {
  state: RepoState;
  root: string | null;
  branch: string | null;
  head: string | null;
  defaultBranch: string | null;
  isIgnored: boolean | null;
}

export interface WorktreeWork {
  changes: number | null;
  insertions: number | null;
  deletions: number | null;
  ahead: number | null;
}

export interface WorktreeRow {
  path: string;
  name: string;
  branch: string | null;
  changes: number | null;
  ahead: number | null;
  lastActiveAt: number | null;
  /** The last conversation there, whoever it is with. */
  session: string | null;
  /** Whom it is with; Claude goes unsaid. */
  provider?: Provider;
  /** Whose own program made it, at a place of its own: it is shown and left alone. */
  keeper?: Provider;
  isBusy: boolean;
  isLocked: boolean;
}

export interface SessionWorktree extends WorktreeWork {
  path: string;
  name: string;
  branch: string | null;
  isManaged: boolean;
  /** Worked out from the session's directory while the bridge could not tell: no branch is known. */
  isGuessed?: true;
}

export type WorktreeChange = 'created' | 'opened' | 'entered' | 'left';

export type RemoveReason = '' | 'gone' | 'busy' | 'locked' | 'dirty' | 'refused' | 'failed';

export interface RemoveResult {
  ok: boolean;
  reason: RemoveReason;
  isBranchDeleted: boolean;
}

const MANAGED_FOLDER = '/.claude/worktrees/';
const MAX_INPUT_NAME_CHARS = 4096;
const SHORT_NAME_CHARS = 18;

/** True: something is above zero. False: both are zero. Null: nobody knows. */
export function hasWork(work: Pick<WorktreeWork, 'changes' | 'ahead'>): boolean | null {
  if ((work.changes ?? 0) > 0 || (work.ahead ?? 0) > 0) return true;
  return work.changes === 0 && work.ahead === 0 ? false : null;
}

/** Whether a conversation begun in a worktree of that name opens one that is there already. */
export function opensListed(
  rows: readonly Pick<WorktreeRow, 'name' | 'keeper'>[],
  name: string,
): boolean {
  return rows.some((row) => row.keeper === undefined && row.name === name);
}

/** A worktree the collaboration feature made for itself: `cm-…` on a `cm/…` branch. */
export function isCollabWorktree(row: Pick<WorktreeRow, 'name' | 'branch'>): boolean {
  return row.name.startsWith('cm-') && row.branch?.startsWith('cm/') === true;
}

export function shortName(name: string, max = SHORT_NAME_CHARS): string {
  const characters = Array.from(name);
  return characters.length > max ? `${characters.slice(0, max).join('')}…` : name;
}

/** Whether `path` is the worktree's folder or lies inside it; false without a worktree. */
export function isInWorktree(
  path: string,
  worktree: Pick<SessionWorktree, 'path'> | null,
): boolean {
  if (!worktree) return false;
  const folder = worktree.path.replace(/\/+$/, '');
  return path === folder || path.startsWith(`${folder}/`);
}

/**
 * The worktree of the CLI's that a session launched with `--worktree` stands in, from its
 * directory alone: `<root>/.claude/worktrees/<name>` of a root that holds the tab's folder, with
 * the launch's own name when it gave one. Null for any other directory. All are Linux paths.
 */
export function launchedWorktree(
  cwd: string,
  folder: string,
  name: string | null,
): { path: string; name: string } | null {
  let found: { path: string; name: string } | null = null;
  // The innermost root wins: a tab may stand in a repository inside another one's worktree.
  for (let at = cwd.indexOf(MANAGED_FOLDER); at > 0; at = cwd.indexOf(MANAGED_FOLDER, at + 1)) {
    const root = cwd.slice(0, at);
    const below = cwd.slice(at + MANAGED_FOLDER.length).split('/')[0] ?? '';
    const isHeld = folder === root || folder.startsWith(`${root}/`);
    const isNamed = below !== '' && nameProblem(below) === null && (name ?? below) === below;
    if (isHeld && isNamed) found = { path: `${root}${MANAGED_FOLDER}${below}`, name: below };
  }
  return found;
}

/** What follows `/.claude/worktrees/` in a path, else its last segment. */
export function worktreeNameOf(path: string): string {
  const trimmed = path.replace(/\/+$/, '');
  const at = trimmed.indexOf(MANAGED_FOLDER);
  const below = at < 0 ? '' : trimmed.slice(at + MANAGED_FOLDER.length);
  return below !== '' ? below : trimmed.slice(trimmed.lastIndexOf('/') + 1);
}

const MOVES: Readonly<Record<string, 'entered' | 'left'>> = {
  EnterWorktree: 'entered',
  ExitWorktree: 'left',
};

function inputText(input: unknown, key: string): string {
  const value =
    typeof input === 'object' && input !== null
      ? (input as Record<string, unknown>)[key]
      : undefined;
  return typeof value === 'string' ? value.trim().slice(0, MAX_INPUT_NAME_CHARS) : '';
}

/**
 * What Claude's own finished call to enter or leave a worktree did; null for any other tool. The
 * worktree is the one the call's result reported, else the one its input named, else (for a
 * leave) the one the session was in.
 */
export function worktreeMoveOf(
  tool: string,
  input: unknown,
  reported: { path: string; branch: string | null } | null,
  current: Pick<SessionWorktree, 'name' | 'branch'> | null,
): { change: 'entered' | 'left'; name: string; branch: string | null } | null {
  const change = MOVES[tool];
  if (change === undefined) return null;
  const left = change === 'left' ? current : null;
  const path = inputText(input, 'path');
  const name = reported
    ? worktreeNameOf(reported.path)
    : inputText(input, 'name') || (path ? worktreeNameOf(path) : '') || (left?.name ?? '');
  return { change, name, branch: reported?.branch ?? left?.branch ?? null };
}
