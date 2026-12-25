import { describe, expect, it } from 'vitest';
import {
  hasWork,
  isCollabWorktree,
  isInWorktree,
  launchedWorktree,
  opensListed,
  shortName,
  worktreeMoveOf,
  worktreeNameOf,
} from './worktreeModel';

describe('hasWork', () => {
  it('says yes as soon as one count is above zero, even when the other is unknown', () => {
    expect(hasWork({ changes: 3, ahead: 0 })).toBe(true);
    expect(hasWork({ changes: 0, ahead: 2 })).toBe(true);
    expect(hasWork({ changes: null, ahead: 1 })).toBe(true);
    expect(hasWork({ changes: 4, ahead: null })).toBe(true);
  });

  it('says no only when both are known to be zero', () => {
    expect(hasWork({ changes: 0, ahead: 0 })).toBe(false);
    expect(hasWork({ changes: null, ahead: 0 })).toBeNull();
    expect(hasWork({ changes: 0, ahead: null })).toBeNull();
    expect(hasWork({ changes: null, ahead: null })).toBeNull();
  });
});

describe('opensListed', () => {
  it('is the name of one the app looks after, not of one an agent keeps for itself', () => {
    const rows = [{ name: 'fix-login' }, { name: '8f5e', keeper: 'codex' }] as const;
    expect(opensListed(rows, 'fix-login')).toBe(true);
    expect(opensListed(rows, 'fix')).toBe(false);
    expect(opensListed(rows, '8f5e')).toBe(false);
    expect(opensListed(rows, '')).toBe(false);
  });
});

describe('isCollabWorktree', () => {
  it('takes a `cm-` name on a `cm/` branch for one the collaboration feature made', () => {
    expect(isCollabWorktree({ name: 'cm-work-12', branch: 'cm/work/12' })).toBe(true);
    expect(isCollabWorktree({ name: 'cm-work-12', branch: 'worktree-cm-work-12' })).toBe(false);
    expect(isCollabWorktree({ name: 'fix-login', branch: 'cm/work/12' })).toBe(false);
    expect(isCollabWorktree({ name: 'cm-work-12', branch: null })).toBe(false);
  });
});

describe('shortName', () => {
  it('keeps 18 characters and marks what it cut', () => {
    expect(shortName('bright-running-fox')).toBe('bright-running-fox');
    expect(shortName('bright-running-foxes')).toBe('bright-running-fox…');
    expect(shortName('fix-login', 3)).toBe('fix…');
    expect(shortName('')).toBe('');
  });
});

describe('isInWorktree', () => {
  const worktree = { path: '/repo/.claude/worktrees/fix-login' };

  it('is the worktree’s folder and everything under it', () => {
    expect(isInWorktree('/repo/.claude/worktrees/fix-login', worktree)).toBe(true);
    expect(isInWorktree('/repo/.claude/worktrees/fix-login/src/app', worktree)).toBe(true);
    expect(isInWorktree('/repo/.claude/worktrees/fix-login', { path: `${worktree.path}/` })).toBe(
      true,
    );
  });

  it('is no other folder, however alike its name, and nothing without a worktree', () => {
    expect(isInWorktree('/repo/.claude/worktrees/fix-login-2', worktree)).toBe(false);
    expect(isInWorktree('/repo', worktree)).toBe(false);
    expect(isInWorktree('/repo/.claude/worktrees/fix-login', null)).toBe(false);
  });
});

describe('worktreeNameOf', () => {
  it('is what follows the managed folder', () => {
    expect(worktreeNameOf('/repo/.claude/worktrees/fix-login')).toBe('fix-login');
    expect(worktreeNameOf('/repo/.claude/worktrees/fix-login/')).toBe('fix-login');
    expect(worktreeNameOf('/repo/.claude/worktrees/feature/login')).toBe('feature/login');
  });

  it('is the folder’s own name anywhere else', () => {
    expect(worktreeNameOf('/work/trees/hotfix')).toBe('hotfix');
    expect(worktreeNameOf('/work/trees/hotfix//')).toBe('hotfix');
    expect(worktreeNameOf('/repo/.claude/worktrees/')).toBe('worktrees');
    expect(worktreeNameOf('/')).toBe('');
  });
});

describe('worktreeMoveOf', () => {
  const reported = { path: '/repo/.claude/worktrees/fix-login', branch: 'worktree-fix-login' };

  it('is nothing for any other tool', () => {
    expect(worktreeMoveOf('Bash', { name: 'x' }, reported, null)).toBeNull();
  });

  it('names an entered worktree by what the call reported, then by what it asked for', () => {
    expect(worktreeMoveOf('EnterWorktree', { name: 'other' }, reported, null)).toEqual({
      change: 'entered',
      name: 'fix-login',
      branch: 'worktree-fix-login',
    });
    expect(worktreeMoveOf('EnterWorktree', { name: ' other ' }, null, null)).toEqual({
      change: 'entered',
      name: 'other',
      branch: null,
    });
    expect(
      worktreeMoveOf('EnterWorktree', { path: '/repo/.claude/worktrees/by-path' }, null, null),
    ).toMatchObject({ name: 'by-path' });
    expect(worktreeMoveOf('EnterWorktree', {}, null, { name: 'old', branch: 'b' })).toEqual({
      change: 'entered',
      name: '',
      branch: null,
    });
    expect(worktreeMoveOf('EnterWorktree', 'not an object', null, null)).toMatchObject({
      name: '',
    });
  });

  it('names a left worktree by the one the session was in when nothing else says', () => {
    const current = { name: 'fix-login', branch: 'worktree-fix-login' };
    expect(worktreeMoveOf('ExitWorktree', { action: 'keep' }, null, current)).toEqual({
      change: 'left',
      name: 'fix-login',
      branch: 'worktree-fix-login',
    });
    expect(worktreeMoveOf('ExitWorktree', { action: 'keep' }, null, null)).toEqual({
      change: 'left',
      name: '',
      branch: null,
    });
    expect(
      worktreeMoveOf(
        'ExitWorktree',
        {},
        { path: '/repo/.claude/worktrees/x', branch: null },
        current,
      ),
    ).toEqual({ change: 'left', name: 'x', branch: 'worktree-fix-login' });
  });
});

describe('launchedWorktree', () => {
  const ROOT = '/mnt/cm-host/c/Users/user1/repo';
  const tree = (name: string) => ({ path: `${ROOT}/.claude/worktrees/${name}`, name });

  it('is the CLI’s worktree a directory stands in, for a root that holds the tab’s folder', () => {
    expect(launchedWorktree(`${ROOT}/.claude/worktrees/big-check`, ROOT, null)).toEqual(
      tree('big-check'),
    );
    expect(
      launchedWorktree(`${ROOT}/.claude/worktrees/big-check/src/a`, `${ROOT}/src`, null),
    ).toEqual(tree('big-check'));
    expect(launchedWorktree(`${ROOT}/.claude/worktrees/big-check`, ROOT, 'big-check')).toEqual(
      tree('big-check'),
    );
  });

  it('is nothing for another name, another repository, or no worktree of the CLI’s', () => {
    expect(launchedWorktree(`${ROOT}/.claude/worktrees/other`, ROOT, 'big-check')).toBeNull();
    expect(launchedWorktree('/work/elsewhere/.claude/worktrees/x', ROOT, null)).toBeNull();
    expect(launchedWorktree(`${ROOT}-2/.claude/worktrees/x`, ROOT, null)).toBeNull();
    expect(launchedWorktree(`${ROOT}/src`, ROOT, null)).toBeNull();
    expect(launchedWorktree(`${ROOT}/.claude/worktrees/`, ROOT, null)).toBeNull();
    expect(launchedWorktree(`${ROOT}/.claude/worktrees/-x`, ROOT, null)).toBeNull();
    expect(launchedWorktree('/.claude/worktrees/x', '/', null)).toBeNull();
  });

  it('takes the innermost repository when one stands in another’s worktree', () => {
    const outer = `${ROOT}/.claude/worktrees/a`;
    expect(launchedWorktree(`${outer}/.claude/worktrees/b`, outer, null)).toEqual({
      path: `${outer}/.claude/worktrees/b`,
      name: 'b',
    });
    expect(launchedWorktree(`${outer}/.claude/worktrees/b`, ROOT, null)).toEqual(tree('a'));
  });
});
