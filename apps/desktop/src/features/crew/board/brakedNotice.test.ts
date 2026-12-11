import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewBoardBudget } from '@/ipc/types';
import { brakedToast, isNewBrake } from './brakedNotice';

const t = i18n.t.bind(i18n);
const NOW = Date.parse('2026-12-11T06:20:00Z');
const budget = (brakedUntil?: string): CrewBoardBudget => ({
  turns: 20,
  limit: 20,
  mode: 'on',
  ...(brakedUntil ? { brakedUntil } : {}),
});
const UNTIL = '2026-12-11T07:00:00Z';

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});
beforeEach(() => localStorage.removeItem('cm:crew-braked'));

describe('a goal whose board ran out of its hour’s turns', () => {
  it('is told once, with how many turns, when it reaches everyone again and the way there', () => {
    const onView = vi.fn();
    const toast = brakedToast(
      { goal: 'o1role', title: '登入「改版」', budget: budget(UNTIL) },
      t,
      NOW,
      'zh-TW',
      onView,
    );
    expect(toast?.title).toBe('「登入『改版』」的討論板先改成只給駕駛員');
    expect(toast?.description).toMatch(/^這一小時已用滿 20 次回合，\d\d:\d\d 恢復。$/);
    toast?.action?.onAction();
    expect(onView).toHaveBeenCalled();
    // Read again, from the board or after a reload within the hour: nothing more is said.
    expect(
      brakedToast(
        { goal: 'o1role', title: '登入改版', budget: budget(UNTIL) },
        t,
        NOW,
        'zh-TW',
        onView,
      ),
    ).toBeNull();
  });

  it('is told again for a new brake, and never for one that is over or for none', () => {
    expect(isNewBrake('o1role', UNTIL, NOW)).toBe(true);
    expect(isNewBrake('o1role', UNTIL, NOW)).toBe(false);
    expect(isNewBrake('o1role', '2026-12-11T08:00:00Z', NOW)).toBe(true);
    expect(isNewBrake('o2scrl', UNTIL, NOW)).toBe(true);
    const later = Date.parse('2026-12-11T09:00:00Z');
    expect(
      brakedToast(
        { goal: 'o3sign', title: 'x', budget: budget(UNTIL) },
        t,
        later,
        'zh-TW',
        () => {},
      ),
    ).toBeNull();
    expect(
      brakedToast({ goal: 'o3sign', title: 'x', budget: budget() }, t, NOW, 'zh-TW', () => {}),
    ).toBeNull();
  });

  it('forgets brakes that are over as it keeps a new one', () => {
    isNewBrake('o1role', UNTIL, NOW);
    isNewBrake('o2scrl', '2026-12-11T12:00:00Z', Date.parse('2026-12-11T11:30:00Z'));
    expect(JSON.parse(localStorage.getItem('cm:crew-braked') ?? '{}')).toEqual({
      o2scrl: '2026-12-11T12:00:00Z',
    });
  });

  it('says it without a title it does not know', () => {
    const toast = brakedToast(
      { goal: 'o9', title: undefined, budget: budget(UNTIL) },
      t,
      NOW,
      'zh-TW',
      () => {},
    );
    expect(toast?.title).toBe('討論板先改成只給駕駛員');
  });
});
