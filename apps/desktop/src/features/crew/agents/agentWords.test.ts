import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { agentCounts, agentDots, agentLabel, agentParts, agentShortParts } from './agentWords';
import { type CrewAgent, inShowOrder } from './fields';

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

const counts = (running: number, done: number, failed: number) => ({
  running,
  done,
  failed,
  items: [],
});

describe('a task’s subagents at a glance', () => {
  it('says how many run and how many ended, failures apart', () => {
    expect(agentParts(counts(3, 5, 0), t)).toEqual([
      { tone: 'live', text: '3 個子代理執行中' },
      { tone: 'plain', text: '5 個完成' },
    ]);
    expect(agentParts(counts(0, 5, 0), t)).toEqual([{ tone: 'plain', text: '5 個子代理已完成' }]);
    expect(agentParts(counts(0, 4, 1), t).map((part) => part.text)).toEqual([
      '4 個子代理已完成',
      '1 個失敗',
    ]);
    expect(agentParts(counts(0, 0, 2), t)).toEqual([{ tone: 'danger', text: '2 個子代理失敗' }]);
    expect(agentLabel(counts(1, 2, 1), t)).toBe('1 個子代理執行中，2 個完成，1 個失敗');
  });

  it('keeps every count where the sentence does not fit, in short words or by kind', () => {
    expect(agentShortParts(counts(3, 9, 1), t).map((part) => part.text)).toEqual([
      '執行 3',
      '完成 9',
      '失敗 1',
    ]);
    expect(agentCounts(counts(0, 5, 0))).toEqual([{ state: 'done', count: 5 }]);
    expect(agentCounts(counts(2, 0, 1))).toEqual([
      { state: 'running', count: 2 },
      { state: 'failed', count: 1 },
    ]);
  });

  it('draws a dot for each, running first, then failed, then done, and counts past eight', () => {
    expect(agentDots(counts(1, 2, 1))).toEqual({
      states: ['running', 'failed', 'done', 'done'],
      more: 0,
      moreNarrow: 0,
    });
    const many = agentDots(counts(3, 9, 1));
    expect(many.states).toHaveLength(8);
    expect(many.states.slice(0, 4)).toEqual(['running', 'running', 'running', 'failed']);
    expect(many).toMatchObject({ more: 5, moreNarrow: 8 });
  });
});

it('lists running ones first as they started, then the latest ended', () => {
  const item = (id: string, state: CrewAgent['state'], started: string, ended?: string) => ({
    id,
    title: id,
    state,
    started,
    steps: 1,
    ...(ended ? { ended } : {}),
  });
  const order = inShowOrder([
    item('old', 'done', '2026-12-11T08:00:00Z', '2026-12-11T08:02:00Z'),
    item('first', 'running', '2026-12-11T08:01:00Z'),
    item('failed', 'failed', '2026-12-11T08:03:00Z', '2026-12-11T08:09:00Z'),
    item('second', 'running', '2026-12-11T08:05:00Z'),
  ]);
  expect(order.map((each) => each.id)).toEqual(['first', 'second', 'failed', 'old']);
});
