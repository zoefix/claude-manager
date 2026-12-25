import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TeamLeadChange } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { EventLine } from './EventLine';

describe('a change of leads in the conversation', () => {
  it('says the lead handed over before its usage ran out', async () => {
    const at = '2026-12-05T10:00:00Z';
    const change: TeamLeadChange = {
      from: { worker: { account: 'a1' }, name: 'Work' },
      to: { worker: { account: 'a2' }, name: 'Personal' },
      cause: 'nearly_full',
      at,
    };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
    );
    expect(await screen.findByRole('note')).toHaveTextContent(
      /^Work 額度快用完，改由 Personal 擔任駕駛員，對話接續 · /,
    );
    view.unmount();
  });

  it.each([
    ['zh-TW', /^Work 額度用完，改由 Personal 擔任駕駛員，對話接續 · /],
    ['zh-CN', /^Work 额度用完，改由 Personal 担任驾驶员，对话接续 · /],
    ['en', /^Work ran out of usage; Personal is the pilot now and the conversation goes on · /],
    ['ja', /^Work が利用枠を使い切ったため、Personal がパイロットを引き継ぎ、会話を続けます · /],
  ] as const)('says in %s that the lead ran out, naming no window', async (language, said) => {
    const at = '2026-12-05T10:00:00Z';
    const change: TeamLeadChange = {
      from: { worker: { account: 'a1' }, name: 'Work' },
      to: { worker: { account: 'a2' }, name: 'Personal' },
      cause: 'usage_limit',
      at,
    };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
      { language },
    );
    const line = await screen.findByRole('note');
    expect(line).toHaveTextContent(said);
    expect(line.querySelector('svg')).toHaveClass('lucide-clock');
    view.unmount();
  });

  it.each([
    ['zh-TW', /^之前的對話紀錄不在了，Work 開了新對話接手 · /],
    ['zh-CN', /^之前的对话记录不在了，Work 开了新对话接手 · /],
    ['en', /^The earlier record is gone; Work went on in a new conversation · /],
    ['ja', /^以前の会話の記録がなくなったため、Work が新しい会話で引き継ぎました · /],
  ] as const)('says in %s that the lead went on anew, its record gone', async (language, said) => {
    const at = '2026-12-05T10:00:00Z';
    const work = { worker: { account: 'a1' }, name: 'Work' };
    const change: TeamLeadChange = {
      from: work,
      to: work,
      cause: 'record_missing',
      contextLost: true,
      at,
    };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
      { language },
    );
    expect(await screen.findByRole('note')).toHaveTextContent(said);
    view.unmount();
  });

  it.each([
    ['zh-TW', /^之前的對話不能用現在的 Claude 登入接著做，Work 從摘要開了新對話接手 · /],
    ['zh-CN', /^之前的对话不能用现在的 Claude 登录接着做，Work 从摘要开了新对话接手 · /],
    [
      'en',
      /^The current Claude sign-in can’t continue the earlier conversation; Work went on in a new one from a brief · /,
    ],
    [
      'ja',
      /^いまの Claude のサインインでは以前の会話を続けられないため、Work が要約をもとに新しい会話で引き継ぎました · /,
    ],
  ] as const)('says in %s that the sign-in had the lead go on anew', async (language, said) => {
    const at = '2026-12-05T10:00:00Z';
    const work = { worker: { account: 'a1' }, name: 'Work' };
    const change: TeamLeadChange = { from: work, to: work, contextLost: true, at };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
      { language },
    );
    const line = await screen.findByRole('note');
    expect(line).toHaveTextContent(said);
    expect(line.querySelector('svg')).toHaveClass('lucide-message-square-plus');
    view.unmount();
  });

  it.each([
    ['zh-TW', /^之前的對話不能用現在的 Codex 登入接著做，Work · Codex 從摘要開了新對話接手 · /],
    ['zh-CN', /^之前的对话不能用现在的 Codex 登录接着做，Work · Codex 从摘要开了新对话接手 · /],
    [
      'en',
      /^The current Codex sign-in can’t continue the earlier conversation; Work · Codex went on in a new one from a brief · /,
    ],
    [
      'ja',
      /^いまの Codex のサインインでは以前の会話を続けられないため、Work · Codex が要約をもとに新しい会話で引き継ぎました · /,
    ],
  ] as const)('names Codex’s sign-in in %s where that leads', async (language, said) => {
    const at = '2026-12-05T10:00:00Z';
    const codex = { worker: { codex: 'a1' }, name: 'Work · Codex' };
    const change: TeamLeadChange = { from: codex, to: codex, contextLost: true, at };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
      { language },
    );
    expect(await screen.findByRole('note')).toHaveTextContent(said);
    view.unmount();
  });

  it('is another’s turn where one account’s Claude hands over to its Codex', async () => {
    const at = '2026-12-05T10:00:00Z';
    const change: TeamLeadChange = {
      from: { worker: { account: 'a1' }, name: 'Work · Claude' },
      to: { worker: { codex: 'a1' }, name: 'Work · Codex' },
      cause: 'usage_limit',
      at,
    };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
    );
    expect(await screen.findByRole('note')).toHaveTextContent(
      /^Work · Claude 額度用完，改由 Work · Codex 擔任駕駛員，對話接續 · /,
    );
    view.unmount();
  });

  it.each([
    ['sign_in_ended', /^Work 登入失效，從摘要開了新對話接手 · /],
    ['five_hour_limit', /^Work 5 小時額度用完，從摘要開了新對話接手 · /],
  ] as const)('names no change of leads when one goes on anew after %s', async (cause, said) => {
    const at = '2026-12-05T10:00:00Z';
    const work = { worker: { account: 'a1' }, name: 'Work' };
    const change: TeamLeadChange = { from: work, to: work, cause, contextLost: true, at };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
    );
    expect(await screen.findByRole('note')).toHaveTextContent(said);
    view.unmount();
  });

  it('still names another lead that started afresh, no cause given', async () => {
    const at = '2026-12-05T10:00:00Z';
    const change: TeamLeadChange = {
      from: { worker: { account: 'a1' }, name: 'Work' },
      to: { worker: { account: 'a2' }, name: 'Personal' },
      contextLost: true,
      at,
    };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
    );
    const line = await screen.findByRole('note');
    expect(line).toHaveTextContent(/^Work 交給下一位，改由 Personal 擔任駕駛員，重新開始 · /);
    expect(line.querySelector('svg')).toHaveClass('lucide-flag');
    view.unmount();
  });
});
