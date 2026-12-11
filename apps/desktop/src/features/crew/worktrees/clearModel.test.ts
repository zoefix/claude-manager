import { describe, expect, it } from 'vitest';
import type { CrewClearedWorktrees, CrewKeptWorktree, CrewWorktreeStays } from '@/ipc/types';
import { stayGroups } from './clearModel';

const kept = (task: string, why: CrewWorktreeStays, detail?: string): CrewKeptWorktree => ({
  path: `/repo/.claude/worktrees/cm-${task}`,
  task,
  title: task,
  why,
  ...(detail ? { detail } : {}),
});

const result = (list: CrewKeptWorktree[], keptTotal = list.length): CrewClearedWorktrees => ({
  removed: 3,
  kept: list,
  keptTotal,
  worktrees: { project: 'p', items: [], isMeasuring: false },
});

describe('what stayed after clearing', () => {
  it('is counted by reason, those the person can act on first', () => {
    const groups = stayGroups(
      result([
        kept('t1', 'kept'),
        kept('t2', 'uncommitted'),
        kept('t3', 'kept'),
        kept('t4', 'unmerged'),
      ]),
    );
    expect(groups.map((group) => [group.why, group.count])).toEqual([
      ['uncommitted', 1],
      ['unmerged', 1],
      ['kept', 2],
    ]);
    expect(groups.every((group) => group.items.length === 0)).toBe(true);
  });

  it('keeps each one that stayed for another reason, with its words', () => {
    const odd = kept('t5', 'other', 'its worktree is in the middle of a rebase; it stays');
    const [group] = stayGroups(result([odd]));
    expect(group).toEqual({ why: 'other', count: 1, items: [odd] });
  });

  it('counts the ones past the list', () => {
    expect(stayGroups(result([kept('t1', 'kept')], 4))).toEqual([
      { why: 'kept', count: 1, items: [] },
      { why: 'other', count: 3, items: [] },
    ]);
    expect(stayGroups(result([]))).toEqual([]);
  });
});
