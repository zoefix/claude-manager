import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { DiskMoveReading } from '@/ipc/diskMoves';
import type { DiskMoveStage, InstanceView } from '@/ipc/types';
import { StageClock } from '@/lib/stageClock';
import { codexAlone, codexBeside, sampleInstance } from '@/test/fixtures';
import {
  commandOf,
  isActive,
  isBusy,
  isOutOfReach,
  missingDisk,
  type StatusContext,
  stateLabel,
  stateTone,
  statusDetail,
} from './accountStatus';
import { missingFor, T7, unplugged } from './disk/missingDiskTestKit';

const t = i18n.getFixedT('zh-TW');

function moving(stage: DiskMoveStage): InstanceView {
  const view = sampleInstance('research');
  return {
    ...view,
    status: { ...view.status, state: { kind: 'moving', to: T7, stage, stages: [stage] } },
  };
}

function detail(stage: DiskMoveStage, reading?: Partial<DiskMoveReading>): string[] {
  const view = moving(stage);
  const instance = view.instance.id;
  const context: StatusContext = {
    t,
    language: 'zh-TW',
    proxy: undefined,
    progress: undefined,
    move: reading && {
      instance,
      stage,
      done: 0,
      total: 0,
      remaining: null,
      clock: new StageClock(),
      ...reading,
    },
    now: 0,
    duration: String,
    relative: String,
  };
  return statusDetail(view, context);
}

describe('what an account goes by', () => {
  it('is its number, after the agent a new conversation there is with', () => {
    const personal = sampleInstance('personal');
    expect(commandOf(personal)).toBe('claude2');
    expect(commandOf(codexBeside(personal))).toBe('claude2');
    expect(commandOf(codexAlone(personal))).toBe('codex2');
  });
});

describe('an account whose sandbox is being moved', () => {
  it('is on its way, neither up nor for anyone to press', () => {
    const { status } = moving('copying');
    expect(stateTone(status.state)).toBe('warn');
    expect(stateLabel(status.state, t)).toBe('正在搬移');
    expect(isActive(status.state)).toBe(false);
    expect(isBusy(status.state)).toBe(true);
    expect(isOutOfReach(status)).toBe(true);
  });

  it('says the step, and how far through it once that is known', () => {
    expect(detail('waiting')).toEqual(['排隊中']);
    expect(detail('preparing')).toEqual(['正在準備']);
    expect(detail('copying')).toEqual(['複製沙箱']);
    expect(detail('copying', { done: 429, total: 1000 })).toEqual(['複製沙箱', '42%']);
    // The last report may still be about the step before.
    expect(detail('verifying', { stage: 'copying', done: 1000, total: 1000 })).toEqual([
      '核對副本',
    ]);
  });
});

describe('a disk that is missing', () => {
  it('counts while the account is stopped, unless the company keeps it stopped anyway', () => {
    const { status } = unplugged();
    expect(missingDisk(status)).toEqual(missingFor());
    expect(isOutOfReach(status)).toBe(true);
    expect(missingDisk({ ...status, state: { kind: 'running' } })).toBeUndefined();
    expect(missingDisk({ ...status, copyBlocked: true })).toBeUndefined();
    expect(missingDisk({ ...status, diskMissing: undefined })).toBeUndefined();
  });
});
