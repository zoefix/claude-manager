import { describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { Notice, TeamMemberRef } from '@/ipc/types';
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

describe('a conversation without a terminal that long holds a task', () => {
  it.each([
    [
      'zh-TW',
      ['前端在「登入頁」的對話裡等你 10 分鐘了', '等你在對話裡回答'],
      ['前端在「登入頁」的對話裡等你 1 小時了', '等你在對話裡授權'],
      '等你核准它的計畫',
    ],
    [
      'zh-CN',
      ['前端在“登入頁”的对话里等你 10 分钟了', '等你在对话里回答'],
      ['前端在“登入頁”的对话里等你 1 小时了', '等你在对话里授权'],
      '等你批准它的计划',
    ],
    [
      'en',
      [
        '前端 has waited 10 minutes for you in the conversation on “登入頁”',
        'It waits for your answer in its conversation',
      ],
      [
        '前端 has waited an hour for you in the conversation on “登入頁”',
        'It waits for your permission in its conversation',
      ],
      'It waits for you to approve its plan',
    ],
    [
      'ja',
      ['前端が「登入頁」の会話で 10 分間あなたを待っています', '会話での回答を待っています'],
      ['前端が「登入頁」の会話で 1 時間あなたを待っています', '会話での許可を待っています'],
      '計画の承認を待っています',
    ],
  ])('is said to be one, in %s', (language, question, permission, plan) => {
    const said = (params: Record<string, string>) => {
      const waits = notice({ place: 'conversation', ...params });
      const toast = terminalNoticeToast(waits, i18n.getFixedT(language), vi.fn());
      return [toast?.title, toast?.description];
    };
    expect(said({ kind: 'question' })).toEqual(question);
    expect(said({ kind: 'permission', minutes: '60' })).toEqual(permission);
    expect(said({ kind: 'plan' })[1]).toBe(plan);
  });

  it('is known by who does the task where the notice does not say', () => {
    const codex: TeamMemberRef = { codex: 'a1' };
    const claude: TeamMemberRef = { account: 'a1' };
    const said = (worker?: TeamMemberRef, params: Record<string, string> = {}) =>
      terminalNoticeToast(
        notice({ kind: 'permission', ...params }),
        i18n.getFixedT('zh-TW'),
        vi.fn(),
        worker,
      )?.title;
    const inChat = '前端在「登入頁」的對話裡等你 10 分鐘了';
    const inTerminal = '前端在「登入頁」的終端機等你 10 分鐘了';
    expect(said(codex)).toBe(inChat);
    for (const other of [claude, { agent: 'a1cx' }, undefined]) {
      expect(said(other)).toBe(inTerminal);
    }
    // What the notice says goes first; and such a question is asked in a conversation alone.
    expect(said(claude, { place: 'conversation' })).toBe(inChat);
    expect(said(undefined, { kind: 'question' })).toBe(inChat);
  });
});
