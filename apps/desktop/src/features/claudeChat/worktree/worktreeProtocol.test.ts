import { describe, expect, it } from 'vitest';
import { parseBridgeLine } from '../protocol';

const SESSION = '11111111-2222-4333-8444-555555555555';
const PATH = '/repo/.claude/worktrees/fix-login';
const parse = (message: object) => parseBridgeLine(JSON.stringify(message));
const event = (value: object) => parse({ type: 'event', event: value });

const REPO = {
  type: 'repo_info',
  requestId: 'w-1',
  state: 'ready',
  root: '/repo',
  branch: 'feature/x',
  head: '6ab2677',
  defaultBranch: 'main',
  isIgnored: true,
};
const ROW = {
  path: PATH,
  name: 'fix-login',
  branch: 'worktree-fix-login',
  changes: 3,
  ahead: 2,
  lastActiveAt: 1794648896000,
  session: SESSION,
  isBusy: false,
  isLocked: false,
};
const LIST = { type: 'worktree_list', requestId: 'w-2', isPartial: false, worktrees: [ROW] };
const STATE = {
  path: PATH,
  name: 'fix-login',
  branch: 'worktree-fix-login',
  isManaged: true,
  changes: 3,
  insertions: 42,
  deletions: 7,
  ahead: 2,
};
const STATUS = { type: 'worktree_status', requestId: 'w-3', path: `${PATH}/src`, worktree: STATE };
const REMOVED = {
  type: 'worktree_removed',
  requestId: 'w-4',
  ok: true,
  reason: '',
  isBranchDeleted: true,
};
const RELEASED = { type: 'worktree_released', requestId: 'w-7', ok: true };

describe('the bridge’s answers about worktrees', () => {
  it('are read as they were agreed', () => {
    expect(parse(REPO)).toEqual(REPO);
    expect(parse(LIST)).toEqual(LIST);
    expect(parse(STATUS)).toEqual(STATUS);
    expect(parse(REMOVED)).toEqual(REMOVED);
    expect(parse({ type: 'worktree_ignored', requestId: 'w-5', ok: true })).toEqual({
      type: 'worktree_ignored',
      requestId: 'w-5',
      ok: true,
    });
    expect(parse({ type: 'worktree_failed', requestId: 'w-6' })).toEqual({
      type: 'worktree_failed',
      requestId: 'w-6',
    });
    expect(parse(RELEASED)).toEqual(RELEASED);
  });

  it('are dropped without an id the app could have given', () => {
    for (const requestId of [undefined, null, 7, '', 'W-1', 'w_1', 'w 1', 'w'.repeat(41)]) {
      for (const message of [REPO, LIST, STATUS, REMOVED, RELEASED, { type: 'worktree_failed' }]) {
        expect(parse({ ...message, requestId }), JSON.stringify(requestId)).toBeNull();
      }
    }
  });

  it('take a folder that is no repository with nothing else known', () => {
    for (const state of ['not_repository', 'no_commits', 'no_git']) {
      expect(parse({ type: 'repo_info', requestId: 'w-1', state })).toEqual({
        type: 'repo_info',
        requestId: 'w-1',
        state,
        root: null,
        branch: null,
        head: null,
        defaultBranch: null,
        isIgnored: null,
      });
    }
  });

  it('take a detached head, a missing default branch and an unknown ignore state for null', () => {
    expect(parse({ ...REPO, branch: null, defaultBranch: null, isIgnored: null })).toMatchObject({
      branch: null,
      defaultBranch: null,
      isIgnored: null,
    });
    expect(parse({ ...REPO, isIgnored: 'yes' })).toMatchObject({ isIgnored: null });
    expect(parse({ ...REPO, head: null })).toMatchObject({ state: 'ready', head: null });
  });

  it('drop a repository whose state, root or head is not as agreed', () => {
    for (const change of [
      { state: 'broken' },
      { state: undefined },
      { root: null },
      { root: 'repo' },
      { root: '/repo/../etc' },
      { root: '/re\npo' },
      { root: `/${'a'.repeat(4096)}` },
      { head: 'HEAD' },
      { head: 'abc' },
      { head: 'a'.repeat(41) },
      { head: 7 },
    ]) {
      expect(parse({ ...REPO, ...change }), JSON.stringify(change)).toBeNull();
    }
  });

  it('take a branch that is no branch for none', () => {
    for (const branch of ['', 7, 'a'.repeat(257), 'ma\u0007in', ['main']]) {
      expect(parse({ ...REPO, branch }), JSON.stringify(branch)).toMatchObject({ branch: null });
    }
    expect(parse({ ...REPO, branch: 'a'.repeat(256) })).toMatchObject({ branch: 'a'.repeat(256) });
  });

  it('keep the rows that are whole and leave out the rest', () => {
    const answer = parse({
      ...LIST,
      worktrees: [
        ROW,
        { ...ROW, path: 'relative' },
        { ...ROW, path: '/repo/.claude/worktrees/../../etc' },
        { ...ROW, name: '' },
        { ...ROW, name: 7 },
        { ...ROW, name: 'a\u0000b' },
        'row',
        null,
      ],
    });
    expect(answer).toEqual(LIST);
    expect(parse({ ...LIST, worktrees: 'none' })).toBeNull();
    expect(parse({ ...LIST, worktrees: undefined })).toBeNull();
  });

  it('take what a row does not know, or says wrongly, for unknown', () => {
    const row = (change: object) => {
      const answer = parse({ ...LIST, worktrees: [{ ...ROW, ...change }] });
      return answer?.type === 'worktree_list' ? answer.worktrees[0] : undefined;
    };
    expect(row({ changes: null, ahead: null, lastActiveAt: null, session: null })).toMatchObject({
      changes: null,
      ahead: null,
      lastActiveAt: null,
      session: null,
    });
    for (const count of [-1, 1.5, 1_000_001, '3', Number.NaN]) {
      expect(row({ changes: count, ahead: count }), String(count)).toMatchObject({
        changes: null,
        ahead: null,
      });
    }
    expect(row({ changes: 1_000_000, ahead: 0 })).toMatchObject({ changes: 1_000_000, ahead: 0 });
    expect(row({ lastActiveAt: -5 })).toMatchObject({ lastActiveAt: null });
    expect(row({ lastActiveAt: '1794648896000' })).toMatchObject({ lastActiveAt: null });
    expect(row({ session: 'latest' })).toMatchObject({ session: null });
    expect(row({ session: '../../etc/passwd' })).toMatchObject({ session: null });
    expect(row({ branch: null })).toMatchObject({ branch: null });
    expect(row({ isBusy: 'no', isLocked: 1 })).toMatchObject({ isBusy: false, isLocked: false });
    expect(row({ isBusy: true, isLocked: true })).toMatchObject({ isBusy: true, isLocked: true });
  });

  it('say whom a worktree’s last conversation is with, unless that is Claude', () => {
    const row = (provider: unknown) => {
      const answer = parse({ ...LIST, worktrees: [{ ...ROW, provider }] });
      return answer?.type === 'worktree_list' ? answer.worktrees[0] : undefined;
    };
    expect(row('codex')).toEqual({ ...ROW, provider: 'codex' });
    for (const said of [undefined, null, 'claude', 'later', 7]) {
      expect(row(said), String(said)).toEqual(ROW);
      expect(row(said)).not.toHaveProperty('provider');
    }
  });

  it('say which agent keeps a worktree for itself, and drop one kept by nobody known', () => {
    const rows = (keeper: unknown) => {
      const answer = parse({ ...LIST, worktrees: [{ ...ROW, keeper }] });
      return answer?.type === 'worktree_list' ? answer.worktrees : undefined;
    };
    expect(rows('codex')).toEqual([{ ...ROW, keeper: 'codex' }]);
    for (const said of [undefined, null]) expect(rows(said)).toEqual([ROW]);
    for (const said of ['later', '', 7, ['codex']]) expect(rows(said), String(said)).toEqual([]);
  });

  it('list at most 50 worktrees and say when there were more', () => {
    const many = Array.from({ length: 60 }, (_, index) => ({
      ...ROW,
      path: `/repo/.claude/worktrees/w${index}`,
      name: `w${index}`,
    }));
    const answer = parse({ ...LIST, worktrees: many });
    expect(answer).toMatchObject({ type: 'worktree_list', isPartial: true });
    expect(answer?.type === 'worktree_list' && answer.worktrees).toHaveLength(50);
    expect(parse({ ...LIST, isPartial: true })).toMatchObject({ isPartial: true });
    expect(parse({ ...LIST, isPartial: 'yes' })).toMatchObject({ isPartial: false });
  });

  it('tell a directory in no worktree from one whose worktree could not be read', () => {
    expect(parse({ ...STATUS, worktree: null })).toEqual({ ...STATUS, worktree: null });
    for (const worktree of [
      undefined,
      'fix-login',
      [],
      {},
      { ...STATE, path: 'fix-login' },
      { ...STATE, path: '/repo/x/../y' },
      { ...STATE, name: '' },
      { ...STATE, name: null },
    ]) {
      expect(parse({ ...STATUS, worktree }), JSON.stringify(worktree)).toBeNull();
    }
    for (const path of [undefined, 'src', '/repo/../x', '/re\tpo', 7]) {
      expect(parse({ ...STATUS, path }), JSON.stringify(path)).toBeNull();
    }
  });

  it('take a worktree’s unknown counts for unknown, and only `true` for managed', () => {
    const state = (change: object) => {
      const answer = parse({ ...STATUS, worktree: { ...STATE, ...change } });
      return answer?.type === 'worktree_status' ? answer.worktree : undefined;
    };
    expect(
      state({ changes: null, insertions: -1, deletions: '7', ahead: 2.5, branch: null }),
    ).toMatchObject({
      changes: null,
      insertions: null,
      deletions: null,
      ahead: null,
      branch: null,
    });
    expect(state({ isManaged: 'true' })).toMatchObject({ isManaged: false });
    expect(state({ isManaged: undefined })).toMatchObject({ isManaged: false });
  });

  it('read each way a removal can end, and drop one that names no known reason', () => {
    for (const reason of ['', 'gone', 'busy', 'locked', 'dirty', 'refused', 'failed']) {
      expect(parse({ ...REMOVED, ok: reason === '' || reason === 'gone', reason })).toMatchObject({
        reason,
        ok: reason === '' || reason === 'gone',
      });
    }
    for (const change of [
      { reason: 'vanished' },
      { reason: null },
      { reason: undefined },
      { ok: 'true' },
      { ok: 1 },
      { ok: undefined },
    ]) {
      expect(parse({ ...REMOVED, ...change }), JSON.stringify(change)).toBeNull();
    }
    expect(parse({ ...REMOVED, isBranchDeleted: 'yes' })).toMatchObject({ isBranchDeleted: false });
  });

  it('believe only `true` about the exclude file', () => {
    for (const ok of [false, 'true', 1, null, undefined]) {
      expect(parse({ type: 'worktree_ignored', requestId: 'w-5', ok })).toMatchObject({
        ok: false,
      });
    }
  });

  it('believe only `true` about a lock the tab’s own claude left', () => {
    for (const ok of [false, 'true', 1, null, undefined]) {
      expect(parse({ ...RELEASED, ok })).toEqual({ ...RELEASED, ok: false });
    }
  });

  it('leave the history’s answers to the history', () => {
    expect(parse({ type: 'history_failed', requestId: 'h-1' })).toEqual({
      type: 'history_failed',
      requestId: 'h-1',
    });
    expect(parse({ type: 'worktree_unheard_of', requestId: 'w-1' })).toBeNull();
  });
});

describe('what the plugin says about worktrees', () => {
  it('reads the session’s directory, and drops one that is no absolute path', () => {
    expect(event({ kind: 'cwd', cwd: PATH })).toEqual({
      type: 'event',
      event: { kind: 'cwd', cwd: PATH },
    });
    for (const cwd of [
      undefined,
      null,
      7,
      '',
      'repo',
      '~/repo',
      '/repo/../etc',
      '/repo/..',
      '/re\u001bpo',
      `/${'a'.repeat(4096)}`,
    ]) {
      expect(event({ kind: 'cwd', cwd }), JSON.stringify(cwd)).toBeNull();
    }
    expect(event({ kind: 'cwd', cwd: `/${'a'.repeat(4095)}` })).not.toBeNull();
    expect(event({ kind: 'cwd', cwd: '/repo/..hidden/a..b' })).not.toBeNull();
  });

  it('reads a subagent’s own directory, with or without its branch', () => {
    expect(event({ kind: 'agent_worktree', agent: 'a1', path: PATH, branch: 'w' })).toEqual({
      type: 'event',
      event: { kind: 'agent_worktree', agent: 'a1', path: PATH, branch: 'w' },
    });
    for (const branch of [null, undefined, '', 7, 'a'.repeat(257), 'w\n']) {
      expect(
        event({ kind: 'agent_worktree', agent: 'a1', path: PATH, branch }),
        JSON.stringify(branch),
      ).toMatchObject({ event: { branch: null } });
    }
    expect(event({ kind: 'agent_worktree', agent: 'a1', path: 'x', branch: 'w' })).toBeNull();
    expect(event({ kind: 'agent_worktree', agent: '', path: PATH, branch: 'w' })).toBeNull();
    expect(event({ kind: 'agent_worktree', path: PATH, branch: 'w' })).toBeNull();
  });

  it('reads the worktree a call names, and leaves a bad one out of the event', () => {
    const end = (worktree: unknown) =>
      event({ kind: 'tool_end', id: 't1', isError: false, text: '', worktree });
    expect(end({ path: PATH, branch: 'worktree-fix-login' })).toMatchObject({
      event: { kind: 'tool_end', id: 't1', worktree: { path: PATH, branch: 'worktree-fix-login' } },
    });
    expect(end({ path: PATH, branch: null })).toMatchObject({
      event: { worktree: { path: PATH, branch: null } },
    });
    expect(end({ path: PATH })).toMatchObject({
      event: { worktree: { path: PATH, branch: null } },
    });
    for (const worktree of [undefined, null, PATH, [], {}, { path: 'x' }, { path: '/a/../b' }]) {
      expect(end(worktree), JSON.stringify(worktree)).toMatchObject({
        event: { kind: 'tool_end', id: 't1', worktree: null },
      });
    }
  });

  it('reads the session’s base from hello only as one of its two names', () => {
    const hello = (baseRef: unknown) =>
      parse({ type: 'hello', protocol: 2, cli: '2.1.325', baseRef });
    expect(hello('fresh')).toMatchObject({ baseRef: 'fresh' });
    expect(hello('head')).toMatchObject({ baseRef: 'head' });
    for (const baseRef of [undefined, null, '', 'main', 'HEAD', 'Fresh', 1, true]) {
      expect(hello(baseRef), JSON.stringify(baseRef)).toMatchObject({
        cli: '2.1.325',
        baseRef: null,
      });
    }
  });
});
