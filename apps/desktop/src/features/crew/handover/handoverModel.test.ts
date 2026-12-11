import { describe, expect, it } from 'vitest';
import type { CrewHandover, CrewTask, CrewWatch } from '@/ipc/types';
import { isQuiet, plannedWhy, tasksByGroup } from './handoverModel';

function task(id: string, patch: Partial<CrewTask>): CrewTask {
  return { id, state: 'working', next: 'member', ...patch } as CrewTask;
}

const empty: CrewHandover = {
  goal: 'o1',
  at: '2026-12-05T10:00:00Z',
  tasks: [],
  watches: [],
  jobs: [],
  asks: [],
  answered: [],
  merged: [],
  notes: [],
};

describe('a goal’s handover page', () => {
  it('groups its tasks the rail’s way, the person’s move first', () => {
    const groups = tasksByGroup([
      task('t1', { state: 'waiting', next: 'nobody' }),
      task('t2', { state: 'asking', next: 'you' }),
      task('t3', {}),
      task('t4', { state: 'stopped', next: 'lead', stop: { reason: 'by_you' } }),
      task('t5', { state: 'waiting', next: 'nobody' }),
      task('t6', { state: 'closed', next: 'nobody' }),
    ]);
    expect(groups.map(({ id, tone, tasks }) => [id, tone, tasks.map((each) => each.id)])).toEqual([
      ['you', 'you', ['t2']],
      ['working', 'live', ['t3']],
      ['stopped', 'quiet', ['t4']],
      ['waiting', 'quiet', ['t1', 't5']],
    ]);
  });

  it('marks stopped tasks in trouble', () => {
    const [stopped] = tasksByGroup([task('t1', { state: 'stopped', next: 'lead' })]);
    expect(stopped?.tone).toBe('danger');
  });

  it('is quiet only with nothing planned, noted, open or settled', () => {
    expect(isQuiet(empty)).toBe(true);
    expect(
      isQuiet({ ...empty, answered: [{ id: 'k1', kind: 'report', text: '好', at: '' }] }),
    ).toBe(false);
    const planned = { cause: 'record_too_large' as const, since: '', isAsked: true, until: '' };
    expect(isQuiet({ ...empty, planned })).toBe(false);
    const wait: CrewWatch = {
      id: 'w1',
      project: 'p1',
      goal: 'o1',
      task: 't1',
      condition: { kind: 'time', at: '' },
      deadline: '',
      state: 'pending',
      at: '',
    };
    expect(isQuiet({ ...empty, waits: [wait] })).toBe(false);
  });

  it('says why a switch is planned', () => {
    expect(plannedWhy('nearly_full')).toBe('nearly_full');
    expect(plannedWhy('record_too_large')).toBe('record_too_large');
  });
});
