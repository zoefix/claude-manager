import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { TeamQuotaReading } from '@/ipc/types';
import {
  meterSentence,
  noteShort,
  readWords,
  resetLong,
  resetShort,
  runOutLong,
  runOutShort,
  valueWords,
  windowLabel,
} from './barWords';
import { barOf, spanOf } from './quotaBars';

const t = i18n.t;
const NOW = Date.parse('2026-11-30T10:00:00Z');
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const at = (ms: number) => new Date(NOW + ms).toISOString();
const relative = (time: number) => {
  const minutes = Math.round((NOW - time) / MINUTE);
  return minutes < 60 ? `${minutes} 分鐘前` : `${Math.round(minutes / 60)} 小時前`;
};

function bar(patch: Partial<TeamQuotaReading> = {}) {
  return barOf(
    {
      window: 'five_hour',
      minutes: 300,
      source: 'claude_code',
      usedPercent: 62,
      resetsAt: at(2 * HOUR + 14 * MINUTE),
      observedAt: at(-2 * MINUTE),
      ...patch,
    },
    NOW,
  );
}

const label = (patch: Partial<TeamQuotaReading>) =>
  windowLabel(t, { span: spanOf({ window: 'five_hour', ...patch }), name: patch.name ?? null });

describe('a usage bar’s words', () => {
  it('names a window by its length, with the model it covers first', () => {
    expect(label({ minutes: 300 })).toBe('5 小時');
    expect(label({ minutes: 1440 })).toBe('每日');
    expect(label({ window: 'weekly', minutes: 10_080 })).toBe('每週');
    expect(label({ window: 'weekly', minutes: 43_200 })).toBe('每月');
    expect(label({ window: 'weekly', minutes: 10_080, name: 'Fable' })).toBe('Fable 每週');
    expect(label({ minutes: 1440, name: 'Pro' })).toBe('Pro 每日');
    expect(label({ window: 'weekly', source: 'vendor' })).toBe('點數');
    expect(label({ minutes: 360 })).toBe('6 小時');
    expect(label({ window: 'weekly', minutes: 4320 })).toBe('3 天');
  });

  it('gives the share, 「已滿」 at the limit, and a dash when nothing says how much', () => {
    expect(valueWords(t, bar())).toBe('62%');
    expect(valueWords(t, bar({ usedPercent: 100 }))).toBe('已滿');
    expect(valueWords(t, bar({ usedPercent: undefined }))).toBe('—');
  });

  it('counts a near reset down and gives a far one its day and time', () => {
    expect(resetShort(t, bar(), NOW, 'zh-TW')).toBe('2:14 後恢復');
    expect(resetShort(t, bar({ resetsAt: at(2 * HOUR + 4 * MINUTE) }), NOW, 'zh-TW')).toBe(
      '2:04 後恢復',
    );
    expect(resetShort(t, bar({ resetsAt: at(14 * MINUTE + 5_000) }), NOW, 'zh-TW')).toBe(
      '14 分後恢復',
    );
    expect(resetShort(t, bar({ resetsAt: at(20_000) }), NOW, 'zh-TW')).toBe('即將恢復');
    expect(resetShort(t, bar({ resetsAt: at(3 * DAY) }), NOW, 'zh-TW')).toMatch(
      /^週. \d{2}:\d{2} 恢復$/,
    );
    expect(resetShort(t, bar({ resetsAt: undefined }), NOW, 'zh-TW')).toBe('');
    expect(resetShort(t, bar({ resetsAt: at(-MINUTE) }), NOW, 'zh-TW')).toBe('已恢復');
    expect(resetLong(t, bar(), NOW, 'zh-TW')).toBe('2 小時 14 分後恢復');
    expect(resetLong(t, bar({ resetsAt: at(3 * HOUR) }), NOW, 'zh-TW')).toBe('3 小時後恢復');
  });

  it('says a whole bar for a screen reader: share, nearly full, reset and when it was read', () => {
    expect(meterSentence(t, bar(), NOW, 'zh-TW', relative)).toBe(
      '5 小時額度已用 62%，2 小時 14 分後恢復，2 分鐘前讀取',
    );
    expect(meterSentence(t, bar({ usedPercent: 93 }), NOW, 'zh-TW', relative)).toBe(
      '5 小時額度已用 93%，快用完了，2 小時 14 分後恢復，2 分鐘前讀取',
    );
    expect(
      meterSentence(
        t,
        bar({ usedPercent: 100, name: 'Claude/GPT', observedAt: at(-2 * HOUR) }),
        NOW,
        'zh-TW',
        relative,
      ),
    ).toBe('Claude/GPT 5 小時額度已用完，2 小時 14 分後恢復，這是 2 小時前的讀數');
    expect(meterSentence(t, bar({ resetsAt: at(-MINUTE) }), NOW, 'zh-TW', relative)).toBe(
      '5 小時額度已恢復，等下一次讀數，2 分鐘前讀取',
    );
    expect(
      meterSentence(
        t,
        bar({ resetsAt: at(-15 * HOUR), observedAt: at(-20 * HOUR) }),
        NOW,
        'zh-TW',
        relative,
      ),
    ).toBe('5 小時額度已恢復，等下一次讀數，這是 20 小時前的讀數');
    expect(meterSentence(i18n.getFixedT('en'), bar(), NOW, 'en-US', () => '2 minutes ago')).toBe(
      '5-hour usage: 62% used, Resets in 2 hr 14 min, read 2 minutes ago',
    );
  });

  it('says when a stale reading was read where its reset would be, and a fresh one’s reset', () => {
    const stale = bar({ usedPercent: 71, observedAt: at(-20 * HOUR) });
    expect(noteShort(t, bar(), NOW, 'zh-TW', relative)).toBe('2:14 後恢復');
    expect(noteShort(t, stale, NOW, 'zh-TW', relative)).toBe('20 小時前讀取');
    expect(
      noteShort(
        t,
        bar({ resetsAt: at(-15 * HOUR), observedAt: at(-20 * HOUR) }),
        NOW,
        'zh-TW',
        relative,
      ),
    ).toBe('20 小時前讀取');
    // The daemon may call one stale that it failed to read again since.
    expect(noteShort(t, bar({ isStale: true }), NOW, 'zh-TW', relative)).toBe('2 分鐘前讀取');
    expect(readWords(i18n.getFixedT('en'), stale, () => '20 hours ago')).toBe('Read 20 hours ago');
    expect(readWords(i18n.getFixedT('ja'), stale, () => '20 時間前')).toBe('20 時間前に読み取り');
  });

  it('says about when a window runs out at this rate: short on a card, in full elsewhere', () => {
    const soon = bar({ usedPercent: 93, runsOutAt: at(25 * MINUTE) });
    expect(runOutShort(t, soon, NOW)).toBe('約 25 分鐘後用完');
    expect(runOutLong(t, soon, NOW)).toBe('照目前速度約 25 分鐘後用完（恢復前）');
    expect(runOutShort(t, bar({ runsOutAt: at(HOUR + 50 * MINUTE) }), NOW)).toBe('約 2 小時後用完');
    expect(runOutShort(t, bar(), NOW)).toBe('');
    expect(runOutLong(t, bar(), NOW)).toBe('');
    const week = bar({
      window: 'weekly',
      minutes: 10_080,
      resetsAt: at(5 * DAY),
      runsOutAt: at(3 * DAY),
    });
    expect(runOutShort(t, week, NOW)).toBe('約 3 天後用完');
    const en = i18n.getFixedT('en');
    expect(runOutShort(en, soon, NOW)).toBe('Runs out in ~25m');
    expect(runOutLong(en, bar({ runsOutAt: at(HOUR) }), NOW)).toBe(
      'At this rate, runs out in about 1 hour (before it resets)',
    );
    expect(runOutLong(en, week, NOW)).toBe(
      'At this rate, runs out in about 3 days (before it resets)',
    );
    expect(runOutShort(i18n.getFixedT('ja'), soon, NOW)).toBe('約 25 分で上限');
    expect(runOutLong(i18n.getFixedT('zh-CN'), soon, NOW)).toBe(
      '按目前速度约 25 分钟后用完（恢复前）',
    );
  });

  it('tells a screen reader when a bar runs out at this rate, and nothing of it once stale', () => {
    expect(
      meterSentence(
        t,
        bar({ usedPercent: 93, runsOutAt: at(25 * MINUTE) }),
        NOW,
        'zh-TW',
        relative,
      ),
    ).toBe(
      '5 小時額度已用 93%，快用完了，照目前速度約 25 分鐘後用完（恢復前），2 小時 14 分後恢復，2 分鐘前讀取',
    );
    expect(
      meterSentence(
        t,
        bar({ runsOutAt: at(25 * MINUTE), observedAt: at(-2 * HOUR) }),
        NOW,
        'zh-TW',
        relative,
      ),
    ).toBe('5 小時額度已用 62%，2 小時 14 分後恢復，這是 2 小時前的讀數');
  });

  it('has every word in each of the four languages', () => {
    const keys = [
      'quota.span.five_hour',
      'quota.span.week',
      'quota.named',
      'quota.reset.hours',
      'quota.resetLong.hours',
      'quota.meter',
      'quota.read',
      'quota.stale',
      'quota.fresh',
      'quota.runsOut.minutes',
      'quota.runsOutLong.days',
      'quota.source.vendor',
      'crewLineup.quota.vendor',
      'crewLineup.quota.qoder',
      'crewLineup.host.memoryMeter',
      'crewLineup.host.waiting',
    ];
    for (const language of LANGUAGES) {
      for (const key of keys) {
        expect(i18n.exists(key, { lng: language, fallbackLng: false }), `${language} ${key}`).toBe(
          true,
        );
      }
    }
    expect(i18n.getFixedT('en')('quota.named', { name: 'Fable', span: 'Weekly' })).toBe(
      'Weekly · Fable',
    );
  });
});
