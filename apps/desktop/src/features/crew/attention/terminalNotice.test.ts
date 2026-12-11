import { describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { Notice } from '@/ipc/types';
import { terminalNoticeToast } from './terminalNotice';

const notice = (params: Record<string, string> = {}): Notice => ({
  code: 'crew_terminal_waits',
  instance: null,
  params: {
    minutes: '10',
    project: 'g1',
    goal: 'o1',
    task: 't1',
    title: '登入頁',
    member: '前端',
    question: 'q1',
    kind: 'terminal',
    ...params,
  },
});

// X8DD9AT2.
describe('a terminal that long holds a task', () => {
  it('says who waits how long on what, and opens the task', () => {
    const t = i18n.getFixedT('zh-TW');
    const open = vi.fn();
    const toast = terminalNoticeToast(notice({ menu: 'Select model' }), t, open);
    expect(toast?.title).toBe('前端在「登入頁」的終端機等你 10 分鐘了');
    expect(toast?.description).toBe('停在選單「Select model」，可以在任務裡關掉');
    toast?.action?.onAction();
    expect(open).toHaveBeenCalledWith({ project: 'g1', goal: 'o1', task: 't1' });
    const hour = terminalNoticeToast(notice({ minutes: '60', kind: 'permission' }), t, open);
    expect(hour?.title).toBe('前端在「登入頁」的終端機等你 1 小時了');
    expect(hour?.description).toBe('等你在終端機授權');
  });

  it('reads in every language, and is only about such waits', () => {
    for (const language of ['en', 'ja', 'zh-CN']) {
      const toast = terminalNoticeToast(
        notice({ kind: 'plan' }),
        i18n.getFixedT(language),
        vi.fn(),
      );
      expect(toast?.title).toMatch(/10/);
      expect(toast?.description).not.toMatch(/crewPanels/);
    }
    const english = terminalNoticeToast(notice({ minutes: '60' }), i18n.getFixedT('en'), vi.fn());
    expect(english?.title).toBe('前端 has waited an hour for you in the terminal of “登入頁”');
    const other = { code: 'crew_ask_due', instance: null } as unknown as Notice;
    expect(terminalNoticeToast(other, i18n.getFixedT('en'), vi.fn())).toBeNull();
  });
});
