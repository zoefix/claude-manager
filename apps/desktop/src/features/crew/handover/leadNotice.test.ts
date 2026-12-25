import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { Notice } from '@/ipc/types';
import { leadNoticeToast } from './leadNotice';

const now = Date.parse('2026-12-05T10:00:00Z');

function notice(params: Record<string, string>): Notice {
  return { code: 'crew_lead_nearly_full', instance: null, params };
}

describe('a lead that nearly used up its usage with no one to take over', () => {
  it('names the goal, the lead card, how much it used and when it resets', () => {
    const t = i18n.getFixedT('zh-TW');
    const toast = leadNoticeToast(
      notice({
        goal: 'o1',
        title: '登入頁「改版」',
        name: 'Work',
        window: 'five_hour',
        percent: '92',
        resetsAt: '2026-12-05T12:00:00Z',
      }),
      t,
      now,
      'zh-TW',
    );
    expect(toast?.title).toBe('「登入頁『改版』」的駕駛員額度快用完了');
    expect(toast?.description).toMatch(
      /^Work 的 5 小時額度已用 92%，.+ 恢復，又沒有其他駕駛員卡能接手，可以加一張或空出一張駕駛員卡$/,
    );
    expect(toast?.tone).toBe('warn');
  });

  it('says it of a week, and of a lead card without a name, in each language', () => {
    const weekly = notice({ title: 'Sign-in', window: 'weekly', percent: '95' });
    const said = (language: string) =>
      leadNoticeToast(weekly, i18n.getFixedT(language), now, language);
    expect(said('zh-CN')).toMatchObject({
      title: '“Sign-in”的驾驶员额度快用完了',
      description:
        '驾驶员的每周额度已用 95%，又没有其他驾驶员卡能接手，可以加一张或空出一张驾驶员卡',
    });
    expect(said('en')).toMatchObject({
      title: 'The pilot of “Sign-in” is nearly out of usage',
      description:
        'Pilot has used 95% of its weekly usage, and no other pilot card can take over: add or free another pilot card',
    });
    expect(said('ja')?.description).toMatch(/^パイロットの週間枠を 95% 使用、/);
  });

  it.each([
    [
      'zh-TW',
      'Work · Codex 的每週額度已用 95%，用完後這個目標會等它恢復；加一張 Claude 的駕駛員卡就能接著做',
    ],
    [
      'zh-CN',
      'Work · Codex 的每周额度已用 95%，用完后这个目标会等它恢复；加一张 Claude 的驾驶员卡就能接着做',
    ],
    [
      'en',
      'Work · Codex has used 95% of its weekly usage, and once it runs out the goal waits for the reset: add a Claude pilot card to keep going',
    ],
    [
      'ja',
      'Work · Codex の週間枠を 95% 使用、使い切るとこのゴールはリセットまで待ちます。Claude のパイロットカードを追加すると続けられます',
    ],
  ])('names no other Codex to take over from Codex, in %s', (language, description) => {
    const weekly = notice({
      title: 'Sign-in',
      name: 'Work · Codex',
      window: 'weekly',
      percent: '95',
      provider: 'codex',
    });
    const toast = leadNoticeToast(weekly, i18n.getFixedT(language), now, language);
    expect(toast?.description).toBe(description);
  });

  it('says the same of Claude, whether the notice says whose agent leads or leaves it out', () => {
    const t = i18n.getFixedT('en');
    const params = { title: 'Sign-in', name: 'Work', window: 'weekly', percent: '95' };
    const said = leadNoticeToast(notice({ ...params, provider: 'claude' }), t, now, 'en');
    expect(said).toEqual(leadNoticeToast(notice(params), t, now, 'en'));
    expect(said?.description).toMatch(/no other pilot card can take over/);
  });

  it('is only about a lead', () => {
    const t = i18n.getFixedT('zh-TW');
    const quota = { code: 'crew_quota_nearly_full', instance: null } as Notice;
    expect(leadNoticeToast(quota, t, now, 'zh-TW')).toBeNull();
  });
});
