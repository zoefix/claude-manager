import { describe, expect, it } from 'vitest';
import type { TeamQuotaReading } from '@/ipc/types';
import {
  barOf,
  barsOf,
  cardBars,
  resetTiming,
  runOutTiming,
  runsOutSoon,
  STALE_AFTER_MS,
  spanOf,
} from './quotaBars';

const NOW = Date.parse('2026-11-30T10:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const at = (ms: number) => new Date(NOW + ms).toISOString();

function reading(patch: Partial<TeamQuotaReading> = {}): TeamQuotaReading {
  return {
    window: 'five_hour',
    minutes: 300,
    source: 'claude_code',
    usedPercent: 40,
    resetsAt: at(2 * HOUR),
    observedAt: at(-2 * MINUTE),
    ...patch,
  };
}

describe('a window’s length', () => {
  it('names the lengths the readers send, and counts any other', () => {
    expect(spanOf(reading({ minutes: 300 }))).toEqual({ kind: 'five_hour' });
    expect(spanOf(reading({ minutes: 1440 }))).toEqual({ kind: 'day' });
    expect(spanOf(reading({ window: 'weekly', minutes: 10_080 }))).toEqual({ kind: 'week' });
    expect(spanOf(reading({ window: 'weekly', minutes: 43_200 }))).toEqual({ kind: 'month' });
    expect(spanOf(reading({ minutes: 360 }))).toEqual({ kind: 'hours', count: 6 });
    expect(spanOf(reading({ window: 'weekly', minutes: 4320 }))).toEqual({
      kind: 'days',
      count: 3,
    });
    expect(spanOf(reading({ minutes: 90 }))).toEqual({ kind: 'minutes', count: 90 });
  });

  it('reads an old Claude Code reading by its class, and another source’s unsized pool as credits', () => {
    expect(spanOf(reading({ minutes: undefined, source: undefined }))).toEqual({
      kind: 'five_hour',
    });
    expect(spanOf(reading({ window: 'weekly', minutes: undefined }))).toEqual({ kind: 'week' });
    expect(spanOf(reading({ window: 'weekly', minutes: undefined, source: 'vendor' }))).toEqual({
      kind: 'credits',
    });
  });
});

describe('a bar’s color', () => {
  it('turns amber when nearly full: 90% for a day or less, 95% longer', () => {
    expect(barOf(reading({ usedPercent: 89 }), NOW).tone).toBe('ok');
    expect(barOf(reading({ usedPercent: 90 }), NOW).tone).toBe('warn');
    expect(barOf(reading({ minutes: 1440, usedPercent: 91 }), NOW).tone).toBe('warn');
    const weekly = { window: 'weekly', minutes: 10_080 } as const;
    expect(barOf(reading({ ...weekly, usedPercent: 94 }), NOW).tone).toBe('ok');
    expect(barOf(reading({ ...weekly, usedPercent: 95 }), NOW)).toMatchObject({
      tone: 'warn',
    });
  });

  it('turns red at the limit, said or reached, and knows a limit with no share as full', () => {
    expect(barOf(reading({ usedPercent: 100 }), NOW)).toMatchObject({ tone: 'full', percent: 100 });
    expect(barOf(reading({ usedPercent: 70, isLimited: true }), NOW).tone).toBe('full');
    expect(barOf(reading({ usedPercent: undefined, isLimited: true }), NOW)).toMatchObject({
      tone: 'full',
      percent: 100,
    });
    expect(barOf(reading({ usedPercent: undefined }), NOW)).toMatchObject({
      tone: 'ok',
      percent: null,
    });
  });

  it('empties a window that reset since its reading, whatever it said', () => {
    expect(
      barOf(reading({ usedPercent: 100, isLimited: true, resetsAt: at(-MINUTE) }), NOW),
    ).toMatchObject({ hasReset: true, percent: null, tone: 'ok' });
  });

  it('marks a reading over an hour old', () => {
    expect(barOf(reading({ observedAt: at(-STALE_AFTER_MS) }), NOW).isStale).toBe(false);
    expect(barOf(reading({ observedAt: at(-STALE_AFTER_MS - MINUTE) }), NOW).isStale).toBe(true);
  });
});

describe('a card’s windows', () => {
  const named = (name: string, usedPercent: number) =>
    reading({ window: 'weekly', minutes: 10_080, name, usedPercent });

  it('keeps every window once, in the daemon’s order', () => {
    const bars = barsOf(
      { windows: [reading(), named('Fable', 30), named('Fable', 31), named('Opus', 5)] },
      NOW,
    );
    expect(bars.map((bar) => bar.key)).toEqual(['five_hour', 'week:Fable', 'week:Opus']);
    expect(barsOf(null, NOW)).toEqual([]);
  });

  it('shows the fullest alone while there is room', () => {
    const bars = barsOf({ windows: [reading(), named('Fable', 71), named('Opus', 5)] }, NOW);
    expect(cardBars(bars).map((bar) => bar.key)).toEqual(['week:Fable']);
  });

  it('adds a second only when that one is nearly full too, a reached limit first', () => {
    const bars = barsOf(
      { windows: [reading({ usedPercent: 92 }), named('Fable', 100), named('Opus', 97)] },
      NOW,
    );
    expect(cardBars(bars).map((bar) => bar.key)).toEqual(['week:Fable', 'week:Opus']);
  });

  it('leaves out one that reset since its reading', () => {
    const bars = barsOf({ windows: [reading({ usedPercent: 99, resetsAt: at(-MINUTE) })] }, NOW);
    expect(cardBars(bars)).toEqual([]);
  });
});

describe('when a window resets', () => {
  it('counts down under twelve hours, and gives the time after', () => {
    expect(resetTiming(NOW - 1, NOW)).toEqual({ kind: 'passed' });
    expect(resetTiming(NOW + 30_000, NOW)).toEqual({ kind: 'soon' });
    expect(resetTiming(NOW + 14 * MINUTE + 30_000, NOW)).toEqual({ kind: 'minutes', minutes: 14 });
    expect(resetTiming(NOW + 2 * HOUR + 14 * MINUTE, NOW)).toEqual({
      kind: 'hours',
      hours: 2,
      minutes: 14,
    });
    expect(resetTiming(NOW + 13 * HOUR, NOW)).toEqual({ kind: 'at', at: NOW + 13 * HOUR });
  });
});

describe('when a window runs out at this rate', () => {
  const runsOut = (patch: Partial<TeamQuotaReading>) => barOf(reading(patch), NOW).runsOutAt;

  it('is kept while it is ahead and before the reset, from a fresh reading short of its limit', () => {
    expect(runsOut({ runsOutAt: at(40 * MINUTE) })).toBe(NOW + 40 * MINUTE);
    expect(runsOut({})).toBeNull();
    expect(runsOut({ runsOutAt: at(-MINUTE) })).toBeNull();
    expect(runsOut({ runsOutAt: at(2 * HOUR) })).toBeNull();
    expect(runsOut({ runsOutAt: at(40 * MINUTE), observedAt: at(-2 * HOUR) })).toBeNull();
    expect(runsOut({ runsOutAt: at(40 * MINUTE), isStale: true })).toBeNull();
    expect(runsOut({ runsOutAt: at(40 * MINUTE), usedPercent: 100 })).toBeNull();
    expect(runsOut({ runsOutAt: at(40 * MINUTE), resetsAt: at(-MINUTE) })).toBeNull();
    expect(runsOut({ runsOutAt: 'soon' })).toBeNull();
    // 「Before it resets」 needs a reset to be before.
    expect(runsOut({ runsOutAt: at(40 * MINUTE), resetsAt: undefined })).toBeNull();
  });

  it('is said as an estimate: minutes, to the nearest five past ten, then hours, then days', () => {
    const timing = (left: number) => runOutTiming(NOW + left, NOW);
    expect(timing(20_000)).toEqual({ kind: 'minutes', count: 1 });
    expect(timing(7 * MINUTE + 10_000)).toEqual({ kind: 'minutes', count: 7 });
    expect(timing(37 * MINUTE)).toEqual({ kind: 'minutes', count: 35 });
    expect(timing(58 * MINUTE)).toEqual({ kind: 'hours', count: 1 });
    expect(timing(2 * HOUR + 40 * MINUTE)).toEqual({ kind: 'hours', count: 3 });
    expect(timing(35 * HOUR)).toEqual({ kind: 'hours', count: 35 });
    expect(timing(2 * DAY + 5 * HOUR)).toEqual({ kind: 'days', count: 2 });
  });

  it('is soon within the hour', () => {
    expect(runsOutSoon({ runsOutAt: NOW + HOUR }, NOW)).toBe(true);
    expect(runsOutSoon({ runsOutAt: NOW + HOUR + MINUTE }, NOW)).toBe(false);
    expect(runsOutSoon({ runsOutAt: null }, NOW)).toBe(false);
  });
});

describe('a reading the daemon calls stale', () => {
  it('shows as stale even when it was read moments ago', () => {
    const now = Date.parse('2026-11-30T10:00:00Z');
    const bar = barOf(
      {
        window: 'weekly',
        minutes: 10080,
        usedPercent: 100,
        isLimited: true,
        isStale: true,
        observedAt: new Date(now - 60_000).toISOString(),
      },
      now,
    );
    expect(bar.isStale).toBe(true);
  });
});
