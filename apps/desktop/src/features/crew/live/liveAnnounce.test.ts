import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { TeamJobEvent, TeamJobItem } from '@/ipc/types';
import { ANNOUNCE_MS, announcementOf, useLiveAnnouncement } from './liveAnnounce';

function events(items: TeamJobItem[], from = 1): TeamJobEvent[] {
  return items.map((item, index) => ({ seq: from + index, at: '2026-11-17T08:00:00Z', item }));
}

const t = i18n.getFixedT('zh-TW');
const bash: TeamJobItem = {
  kind: 'tool',
  id: 't1',
  name: 'Read',
  input: { file_path: '/repo/test_wordfreq.py' },
};

afterEach(() => {
  vi.useRealTimers();
});

describe('what is announced', () => {
  it('says the most telling thing that happened', () => {
    expect(announcementOf(events([bash]), 'Lucky', t)).toBe('Lucky：正在讀取 test_wordfreq.py');
    expect(announcementOf(events([bash, { kind: 'text', text: 'Hi' }]), 'Lucky', t)).toBe(
      'Lucky 傳來新的訊息',
    );
    expect(
      announcementOf(events([{ kind: 'finished', isError: false, text: '' }]), 'Lucky', t),
    ).toBe('Lucky 完成了這一輪工作');
    expect(
      announcementOf(events([{ kind: 'output', stream: 'stdout', text: 'x' }]), 'Lucky', t),
    ).toBe('Lucky 有新的輸出');
    expect(announcementOf(events([{ kind: 'todos', items: [] }]), 'Lucky', t)).toBeNull();
    expect(
      announcementOf(
        events([
          { kind: 'text', text: 'Hi' },
          { kind: 'message', from: 'helper', text: 'Strength meter too?', images: [] },
        ]),
        'Lucky',
        t,
      ),
    ).toBe('Lucky 收到隊友在討論板的話');
  });
});

describe('announcing as it goes', () => {
  it('speaks at most once in a while, and not about what was there before', () => {
    vi.useFakeTimers();
    const history = events([{ kind: 'text', text: 'Old' }]);
    const { result, rerender } = renderHook(
      ({ list }) => useLiveAnnouncement(list, 'Lucky', true),
      { initialProps: { list: history } },
    );
    act(() => vi.advanceTimersByTime(ANNOUNCE_MS));
    expect(result.current).toBe('');

    const first = [...history, ...events([bash], 2)];
    rerender({ list: first });
    act(() => vi.advanceTimersByTime(0));
    expect(result.current).toBe('Lucky：正在讀取 test_wordfreq.py');

    const second = [...first, ...events([{ kind: 'text', text: 'Found it' }], 3)];
    rerender({ list: second });
    act(() => vi.advanceTimersByTime(ANNOUNCE_MS - 100));
    expect(result.current).toBe('Lucky：正在讀取 test_wordfreq.py');
    act(() => vi.advanceTimersByTime(100));
    expect(result.current).toBe('Lucky 傳來新的訊息');
  });
});
