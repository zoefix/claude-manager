// What the bridge answers about the folder's repository and its worktrees
// (guest/claude-gui/worktrees.py). Like every other line from Linux it is untrusted: an answer
// whose id, enum or path is not as agreed is dropped, and what is left is only ever drawn as text.
import { parseSessionId } from '../history/historyProtocol';
import { isKnownProvider, type SaidProvider, saidProvider } from '../provider';
import { isRecord } from '../wireValues';
import type {
  RemoveReason,
  RemoveResult,
  RepoInfo,
  RepoState,
  SessionWorktree,
  WorktreeBase,
  WorktreeRow,
} from './worktreeModel';

const MAX_PATH_CHARS = 4096;
const MAX_BRANCH_CHARS = 256;
const MAX_NAME_CHARS = 256;
const MAX_ROWS = 50;
const MAX_COUNT = 1_000_000;
const MAX_TIME_MS = 8.64e15;
const REQUEST_ID = /^[0-9a-z-]{1,40}$/;
const HEAD = /^[0-9a-f]{4,40}$/i;
const CONTROL = /\p{Cc}/u;
const REPO_STATES: readonly RepoState[] = ['ready', 'not_repository', 'no_commits', 'no_git'];
const REMOVE_REASONS: readonly RemoveReason[] = [
  '',
  'gone',
  'busy',
  'locked',
  'dirty',
  'refused',
  'failed',
];

export type WorktreeMessage =
  | ({ type: 'repo_info'; requestId: string } & RepoInfo)
  | {
      type: 'worktree_list';
      requestId: string;
      isPartial: boolean;
      worktrees: readonly WorktreeRow[];
    }
  | {
      type: 'worktree_status';
      requestId: string;
      path: string;
      /** Null: the path is in no linked worktree, or in the folder's own checkout. */
      worktree: SessionWorktree | null;
    }
  | ({ type: 'worktree_removed'; requestId: string } & RemoveResult)
  | { type: 'worktree_ignored'; requestId: string; ok: boolean }
  /** `ok`: no lock of the tab's own `claude` is left on the worktree. */
  | { type: 'worktree_released'; requestId: string; ok: boolean }
  /** The command could not be run at all. */
  | { type: 'worktree_failed'; requestId: string };

export type WorktreeMessageType = WorktreeMessage['type'];

/** An absolute Linux path, as the wire allows one; null for anything else. */
export function parseGuestPath(value: unknown): string | null {
  if (typeof value !== 'string' || !value.startsWith('/')) return null;
  if (value.length > MAX_PATH_CHARS || CONTROL.test(value)) return null;
  return value.split('/').includes('..') ? null : value;
}

/** A branch's name; null for none and for anything that is not one. */
export function parseBranch(value: unknown): string | null {
  return typeof value === 'string' &&
    value !== '' &&
    value.length <= MAX_BRANCH_CHARS &&
    !CONTROL.test(value)
    ? value
    : null;
}

/** `{ path, branch }` as the plugin reports a worktree; null when the path is not one. */
export function parseWorktreeRef(value: unknown): { path: string; branch: string | null } | null {
  if (!isRecord(value)) return null;
  const path = parseGuestPath(value.path);
  return path === null ? null : { path, branch: parseBranch(value.branch) };
}

export function parseBaseRef(value: unknown): WorktreeBase | null {
  return value === 'fresh' || value === 'head' ? value : null;
}

function worktreeName(value: unknown): string | null {
  return typeof value === 'string' &&
    value !== '' &&
    value.length <= MAX_NAME_CHARS &&
    !CONTROL.test(value)
    ? value
    : null;
}

function count(value: unknown): number | null {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= MAX_COUNT
    ? value
    : null;
}

function time(value: unknown): number | null {
  return typeof value === 'number' && value >= 0 && value <= MAX_TIME_MS ? Math.floor(value) : null;
}

function parseRepo(raw: Record<string, unknown>): RepoInfo | null {
  const state = REPO_STATES.find((known) => known === raw.state);
  if (state === undefined) return null;
  const root = parseGuestPath(raw.root);
  const head = typeof raw.head === 'string' && HEAD.test(raw.head) ? raw.head : null;
  // A repository is told by its root; a head that is given has to be one.
  if ((state === 'ready' && root === null) || (raw.head != null && head === null)) return null;
  return {
    state,
    root,
    branch: parseBranch(raw.branch),
    head,
    defaultBranch: parseBranch(raw.defaultBranch),
    isIgnored: typeof raw.isIgnored === 'boolean' ? raw.isIgnored : null,
  };
}

function parseRow(raw: unknown): WorktreeRow | null {
  if (!isRecord(raw)) return null;
  const path = parseGuestPath(raw.path);
  const name = worktreeName(raw.name);
  const keeper = raw.keeper ?? undefined;
  // One kept by who knows whom is not shown as the app's own, which can be removed.
  const isKept = isKnownProvider(keeper);
  if (path === null || name === null || (keeper !== undefined && !isKept)) return null;
  return {
    path,
    name,
    branch: parseBranch(raw.branch),
    changes: count(raw.changes),
    ahead: count(raw.ahead),
    lastActiveAt: time(raw.lastActiveAt),
    session: parseSessionId(raw.session),
    ...saidProvider(raw.provider as SaidProvider),
    ...(isKept ? { keeper } : {}),
    isBusy: raw.isBusy === true,
    isLocked: raw.isLocked === true,
  };
}

function parseSessionWorktree(raw: Record<string, unknown>): SessionWorktree | null {
  const path = parseGuestPath(raw.path);
  const name = worktreeName(raw.name);
  if (path === null || name === null) return null;
  return {
    path,
    name,
    branch: parseBranch(raw.branch),
    isManaged: raw.isManaged === true,
    changes: count(raw.changes),
    insertions: count(raw.insertions),
    deletions: count(raw.deletions),
    ahead: count(raw.ahead),
  };
}

function present<T>(value: T | null): value is T {
  return value !== null;
}

export function parseWorktreeMessage(raw: Record<string, unknown>): WorktreeMessage | null {
  const { requestId } = raw;
  if (typeof requestId !== 'string' || !REQUEST_ID.test(requestId)) return null;
  switch (raw.type) {
    case 'repo_info': {
      const repo = parseRepo(raw);
      return repo === null ? null : { type: 'repo_info', requestId, ...repo };
    }
    case 'worktree_list':
      return Array.isArray(raw.worktrees)
        ? {
            type: 'worktree_list',
            requestId,
            isPartial: raw.isPartial === true || raw.worktrees.length > MAX_ROWS,
            worktrees: raw.worktrees.slice(0, MAX_ROWS).map(parseRow).filter(present),
          }
        : null;
    case 'worktree_status': {
      const path = parseGuestPath(raw.path);
      if (path === null) return null;
      if (raw.worktree === null)
        return { type: 'worktree_status', requestId, path, worktree: null };
      const worktree = isRecord(raw.worktree) ? parseSessionWorktree(raw.worktree) : null;
      return worktree === null ? null : { type: 'worktree_status', requestId, path, worktree };
    }
    case 'worktree_removed': {
      const reason = REMOVE_REASONS.find((known) => known === raw.reason);
      return reason === undefined || typeof raw.ok !== 'boolean'
        ? null
        : {
            type: 'worktree_removed',
            requestId,
            ok: raw.ok,
            reason,
            isBranchDeleted: raw.isBranchDeleted === true,
          };
    }
    case 'worktree_ignored':
      return { type: 'worktree_ignored', requestId, ok: raw.ok === true };
    case 'worktree_released':
      return { type: 'worktree_released', requestId, ok: raw.ok === true };
    case 'worktree_failed':
      return { type: 'worktree_failed', requestId };
    default:
      return null;
  }
}
