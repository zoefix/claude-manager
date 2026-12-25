import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { Notice } from '@/ipc/types';
import { quotaNoticeToast } from './quotaNotice';

const t = i18n.getFixedT('zh-TW');
const now = Date.parse('2026-12-05T10:00:00Z');

describe('the nearly-full notice', () => {
  it('names the sign-in, the window and when it resets', () => {
    const notice: Notice = {
      code: 'crew_quota_nearly_full',
      instance: null,
      params: {
        name: 'Work',
        window: 'five_hour',
        percent: '95',
        resetsAt: '2026-12-05T12:00:00Z',
        holds: 'true',
      },
    };
    const toast = quotaNoticeToast(notice, t, now, 'zh-TW');
    expect(toast?.title).toBe('Work 的 5 小時額度快滿了');
    expect(toast?.description).toMatch(/^已用 95%，.+ 恢復，重置前先不開新任務$/);
    expect(toast?.tone).toBe('warn');
  });

  it('says new tasks still start where nothing is held yet', () => {
    const notice: Notice = {
      code: 'crew_quota_nearly_full',
      instance: null,
      params: { name: 'Work', window: 'weekly', percent: '92', holds: 'false' },
    };
    const toast = quotaNoticeToast(notice, t, now, 'zh-TW');
    expect(toast?.title).toBe('Work 的每週額度快滿了');
    expect(toast?.description).toBe('已用 92%，目前新任務照常開始');
  });

  it.each([
    ['codex', 'Work · Codex 的每週額度快滿了'],
    ['claude', 'Work · Claude 的每週額度快滿了'],
    // One this version does not know is not called by another's name.
    ['later', 'Work 的每週額度快滿了'],
  ])('says whose it is beside the account where the daemon does: %s', (provider, title) => {
    const notice: Notice = {
      code: 'crew_quota_nearly_full',
      instance: null,
      params: { name: 'Work', provider, window: 'weekly', percent: '92', holds: 'false' },
    };
    expect(quotaNoticeToast(notice, t, now, 'zh-TW')?.title).toBe(title);
  });

  it('is only about the quota', () => {
    const other = { code: 'something_else', instance: null } as unknown as Notice;
    expect(quotaNoticeToast(other, t, now, 'zh-TW')).toBeNull();
  });
});
