import { beforeEach, describe, expect, it } from 'vitest';
import { languageTag } from '@/i18n/language';
import type { DeskNotice, DeskNoticeBody, Language } from '@/ipc/types';
import { formatClockTime } from '@/lib/format';
import { noticeOf } from '../testing/notices';
import { lineOf, spokenLineOf } from './line';
import { type Speech, words } from './words';

const at = (day: number, hour: number, minute: number) => new Date(2026, 11, day, hour, minute);
const now = at(22, 18, 0).getTime();
const tonight = at(22, 20, 33).toISOString();
const nextWeek = at(28, 9, 5).toISOString();

let speech: Speech;
const speak = async (language: Language) => {
  await words.changeLanguage(language);
  speech = { t: words.t, locale: languageTag(language), now };
};
beforeEach(() => speak('zh-TW'));

const told = (body: DeskNoticeBody, what: string, more: Partial<DeskNotice> = {}) =>
  noticeOf('n', body, {
    group: 'computer',
    answer: undefined,
    brief: { who: 'Work', what },
    ...more,
  });
const reached = (limit: Partial<Extract<DeskNoticeBody, { kind: 'quotaReached' }>>) =>
  told(
    { kind: 'quotaReached', window: 'five_hour', until: tonight, ...limit },
    'the daemon’s words, at 20:33',
  );

describe('a used-up limit, on one line', () => {
  it.each<[Language, string, string]>([
    ['zh-CN', 'Claude 5 小时额度已满，', '{time} 恢复'],
    ['zh-TW', 'Claude 5 小時額度已滿，', '{time} 恢復'],
    ['en', 'Claude 5-hour limit reached,', ' resets {time}'],
    ['ja', 'Claude 5 時間枠を使い切り、', '{time} にリセット'],
  ])(
    'says whose it is in few words, and apart from them when it is back: %s',
    async (language, said, back) => {
      await speak(language);
      const ends = (until: string) =>
        back.replace('{time}', formatClockTime(until, now, speech.locale));
      expect(lineOf(reached({ provider: 'claude' }), speech)).toEqual({
        words: said,
        back: ends(tonight),
      });
      // The date is part of when it is back, and so is a comma in it.
      const week = lineOf(
        reached({ provider: 'codex', window: 'seven_day', until: nextWeek }),
        speech,
      );
      expect(week.words).toMatch(/^Codex .+[，、,]$/u);
      expect(week.back).toBe(ends(nextWeek));
    },
  );

  it.each([
    ['5 小時額度用完了，', '20:33 恢復'],
    ['本周 Opus 额度用完了，', '12 月 28 日 09:05 恢复'],
    ['5-hour limit reached,', ' back at 20:33'],
    ['週間の利用枠を使い切りました。', '12月28日 09:05 に回復します'],
  ])('is in the daemon’s own words where it goes unsaid whose it is: %s%s', (said, back) => {
    const limit = { kind: 'quotaReached', window: 'five_hour', until: tonight } as const;
    expect(lineOf(told(limit, said + back), speech)).toEqual({ words: said, back });
    // The same with the content hidden, whoever’s it is.
    expect(lineOf(told({ kind: 'hidden' }, said + back), speech)).toEqual({ words: said, back });
  });

  it('is never called the person’s own where it is the company’s, nor of one not known', () => {
    for (const limit of [
      { provider: 'codex', window: 'workspace' },
      { provider: 'later' as 'codex', window: 'five_hour' },
    ] as const) {
      expect(lineOf(reached(limit), speech)).toEqual({
        words: 'the daemon’s words,',
        back: ' at 20:33',
      });
    }
  });

  it('is said in one sentence', () => {
    const line = 'Work：Codex 5 小時額度已滿，下午8:33 恢復';
    expect(spokenLineOf(reached({ provider: 'codex' }), speech)).toBe(line);
  });
});

it.each<[DeskNoticeBody, string, Partial<DeskNotice>]>([
  [{ kind: 'quotaRestored', window: 'five_hour' }, '5 小時額度恢復了，可以繼續使用', {}],
  [{ kind: 'quotaReachedUndated', window: 'five_hour' }, '5 小時額度用完了', {}],
  [{ kind: 'chatFinished', text: 'x' }, 'Moved it, see you at 10:30', { group: 'finished' }],
  [{ kind: 'hidden' }, 'Moved it, see you at 10:30', { group: 'finished' }],
])('any other card is all one piece: %o', (body, what, more) => {
  expect(lineOf(told(body, what, more), speech)).toEqual({ words: what, back: '' });
});
