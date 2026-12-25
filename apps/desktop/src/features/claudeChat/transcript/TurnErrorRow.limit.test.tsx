// A turn that a used-up limit ended, in an account that has Codex: whose limit it is, and Codex's
// own sentence where it is none that ends by itself.
import { screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import type { Language, Provider } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import type { UsageLimit } from '../limit/limitModel';
import { NoticeRow } from './SystemRows';

const WINDOW =
  'You’ve hit your usage limit. Upgrade to Pro (https://example.com/pro), or try again at 11:00 AM.';
const NOTHING: UsageLimit = { window: null, resetsAt: null };
const at = (day: number, hour: number) => new Date(2026, 11, day, hour, 0).getTime();

let leave = () => {};

beforeEach(() => {
  vi.useFakeTimers({ now: at(23, 9), toFake: ['Date'] });
});

afterEach(() => {
  leave();
  leave = () => {};
  vi.useRealTimers();
});

/** What the row says, in a conversation of Personal's, which has Codex beside Claude. */
async function said(
  provider: Provider,
  limit: UsageLimit,
  { detail = WINDOW, language }: { detail?: string; language?: Language } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(2, 'signedIn');
  const tab = useTerminalStore.getState().openTab(2, 'claude', '/work', {
    chat: true,
    provider,
  });
  const item: ChatItem = { kind: 'notice', id: 'e1', code: 'turn_error', detail, limit };
  showChat(tab, { items: [{ kind: 'user', id: 'u1', text: 'Go', images: [] }, item] });
  const view = renderWithProviders(<NoticeRow tabId={tab} item={item} />, {
    connection,
    ...(language ? { language } : {}),
  });
  leave = () => {
    view.unmount();
    useChatStore.getState().remove(tab);
    useTerminalStore.getState().closeTab(tab);
  };
  return view;
}

describe('a turn that a used-up limit ended', () => {
  it.each<[string, Provider, UsageLimit, string]>([
    [
      'Codex’s five hours',
      'codex',
      { window: 'five_hour', resetsAt: at(23, 11) },
      'Codex 的 5 小時額度用完了，上午11:00 恢復',
    ],
    [
      'Codex’s week, on another day',
      'codex',
      { window: 'seven_day', resetsAt: at(26, 8) },
      'Codex 的每週額度用完了，12月26日 上午8:00 恢復',
    ],
    [
      'a window of Codex’s of another length',
      'codex',
      { window: '30_days', resetsAt: at(26, 8) },
      'Codex 的額度用完了，12月26日 上午8:00 恢復',
    ],
    [
      'Claude’s beside Codex',
      'claude',
      { window: 'five_hour', resetsAt: at(23, 11) },
      'Claude 的 5 小時額度用完了，上午11:00 恢復',
    ],
  ])('says whose it is and until when: %s', async (_, provider, limit, words) => {
    await said(provider, limit);
    expect(await screen.findByText(words)).toBeVisible();
    // What its program said is there to unfold; nothing offers to go on, or another account.
    expect(screen.getByRole('button', { name: '詳細資訊' })).toBeVisible();
    expect(screen.getAllByRole('button')).toHaveLength(1);
  });

  it.each([
    'To use Codex with your ChatGPT plan, upgrade to Plus: https://example.com/plus.',
    'Your workspace is out of credits. Add credits to continue.',
    'Quota exceeded. Check your plan and billing details.',
    WINDOW,
  ])('shows Codex’s own sentence where nothing says that it ends: %s', async (detail) => {
    await said('codex', NOTHING, { detail });
    const row = await screen.findByRole('alert');
    expect(row).toHaveTextContent(`這一輪因錯誤結束：${detail}`);
    expect(row).not.toHaveTextContent('額度用完了');
    expect(screen.queryByRole('button')).toBeNull();
  });

  it.each([
    ['zh-CN', 'Codex 的 5 小时额度用完了，'],
    ['en', 'Codex 5-hour limit reached · resets'],
    ['ja', 'Codex の 5 時間枠を使い切りました（'],
  ] as const)('says it in %s', async (language, words) => {
    await said('codex', { window: 'five_hour', resetsAt: at(23, 11) }, { language });
    expect(await screen.findByRole('alert')).toHaveTextContent(words);
  });
});
