import { describe, expect, it } from 'vitest';
import type { CrewHandIn, CrewTask } from '@/ipc/types';
import { takeInProblem } from '../model/handIn';
import { canCheck, canMarkMerged, canMarkRejected, canWithdraw, waitingOn } from './handInModel';
import { offersOf } from './taskModel';

const task = (patch: Partial<CrewTask> = {}): CrewTask => ({
  id: 't00009',
  goal: 'o00001',
  project: 'g1cmdv',
  title: '登入頁',
  member: 'm3back',
  memberName: '後端',
  worker: { agent: 'a1cx' },
  workerName: 'Codex',
  state: 'done',
  next: 'lead',
  workspace: 'own',
  branch: 'cm/t00009',
  input: { isLive: true, canContinue: true },
  createdAt: '2026-12-01T06:30:00.000Z',
  since: '2026-12-01T06:30:00.000Z',
  ...patch,
});

const handedIn = (patch: Partial<CrewHandIn>): CrewTask =>
  task({
    settledAt: '2026-12-01T06:45:00.000Z',
    handIn: { state: 'queued', at: '2026-12-01T07:00:00.000Z', ...patch },
  });

describe('a task’s hand-in', () => {
  it('may be taken back until the queue has decided', () => {
    for (const state of ['sending', 'queued', 'verifying'] as const) {
      expect(canWithdraw(handedIn({ state }))).toBe(true);
    }
    for (const state of ['merged', 'rejected', 'withdrawn'] as const) {
      expect(canWithdraw(handedIn({ state }))).toBe(false);
    }
    expect(canWithdraw(task())).toBe(false);
  });

  it('is said by hand only where no command tells how it went', () => {
    expect(canMarkMerged(handedIn({ byHand: true }))).toBe(true);
    expect(canMarkRejected(handedIn({ byHand: true }))).toBe(true);
    expect(canMarkMerged(handedIn({}))).toBe(false);
    expect(canMarkRejected(handedIn({}))).toBe(false);
    expect(canMarkMerged(handedIn({ state: 'merged', byHand: true }))).toBe(false);
  });

  it('may be taken back or said merged while what the queue merged is not here', () => {
    const stuck = handedIn({ state: 'merged', reason: 'main does not have commit 9f1c2ab yet' });
    expect(takeInProblem(stuck)).toBe('main does not have commit 9f1c2ab yet');
    expect(canWithdraw(stuck)).toBe(true);
    expect(canMarkMerged(stuck)).toBe(true);
    expect(canMarkRejected(stuck)).toBe(false);
    expect(takeInProblem(handedIn({ state: 'merged' }))).toBeUndefined();
    // Reported again since: that merge is behind it and holds nothing.
    const behind = { ...stuck, settledAt: '2026-12-01T09:00:00.000Z' };
    expect(takeInProblem(behind)).toBeUndefined();
    expect(offersOf(behind)).toMatchObject({ canMerge: true, canClose: true, canMove: true });
  });

  it('is checked now only where a status command can say how it stands', () => {
    expect(canCheck(handedIn({}))).toBe(true);
    expect(canCheck(handedIn({ state: 'verifying' }))).toBe(true);
    expect(canCheck(handedIn({ byHand: true }))).toBe(false);
    expect(canCheck(handedIn({ state: 'sending' }))).toBe(false);
    expect(canCheck(handedIn({ state: 'rejected' }))).toBe(false);
    // What the queue merged is tried again only where it could not be taken in.
    expect(canCheck(handedIn({ state: 'merged' }))).toBe(false);
    expect(canCheck(handedIn({ state: 'merged', reason: 'not pulled yet' }))).toBe(true);
  });

  it('holds later tasks that wait for it', () => {
    const waiting = task({
      id: 'th0004',
      state: 'waiting',
      wait: { reason: 'hand_in', tasks: ['t00009'] },
    });
    const other = task({ id: 'th0006', state: 'waiting', wait: { reason: 'seat' } });
    expect(waitingOn(task(), [waiting, other])).toEqual([waiting]);
  });

  it('keeps the task as it is while on its way', () => {
    expect(offersOf(handedIn({}))).toMatchObject({
      canMerge: false,
      canClose: false,
      canMove: false,
      canFork: true,
    });
    expect(offersOf(handedIn({ state: 'rejected' }))).toMatchObject({
      canMerge: true,
      canClose: true,
      canMove: true,
    });
  });
});

describe('another try', () => {
  it('starts only from work of its own that is still there', () => {
    expect(offersOf(task()).canFork).toBe(true);
    expect(offersOf(task({ workspace: 'goal' })).canFork).toBe(false);
    expect(offersOf(task({ branch: undefined })).canFork).toBe(false);
    expect(offersOf(task({ review: { of: 't00001', round: 1 } })).canFork).toBe(false);
    const at = '2026-12-01T08:00:00.000Z';
    const closed = (how: 'accepted' | 'kept', keepsWorktree?: boolean) =>
      task({ state: 'closed', closed: { how, by: 'user', at, keepsWorktree } });
    expect(offersOf(closed('accepted')).canFork).toBe(false);
    expect(offersOf(closed('accepted', true)).canFork).toBe(true);
    expect(offersOf(closed('kept')).canFork).toBe(true);
  });
});
