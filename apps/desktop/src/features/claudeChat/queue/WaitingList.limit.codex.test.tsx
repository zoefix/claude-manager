// Messages a used-up limit of Codex's keeps.
import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { patchChat, showChat } from '../chatTestKit';
import type { UsageLimit } from '../limit/limitModel';
import { WaitingList } from './WaitingList';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));

const NOW = new Date(2026, 11, 23, 9, 0).getTime();
const HOUR_MS = 3_600_000;

let tab = '';
let leave = () => {};

beforeEach(() => {
  vi.useFakeTimers({ now: NOW, shouldAdvanceTime: true });
  tab = useTerminalStore
    .getState()
    .openTab(2, 'claude', '/work', { chat: true, provider: 'codex' });
  showChat(tab);
});

afterEach(() => {
  leave();
  leave = () => {};
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
  vi.useRealTimers();
});

async function kept(usageLimit: UsageLimit) {
  patchChat(tab, {
    waiting: [{ id: 'a', text: 'then this', images: [], state: 'failed' }],
    usageLimit,
  });
  const onSendNow = vi.fn();
  const view = renderWithProviders(
    <WaitingList
      tabId={tab}
      onTakeBack={vi.fn()}
      onDiscard={vi.fn()}
      onSendNow={onSendNow}
      onEmptied={vi.fn()}
    />,
  );
  leave = view.unmount;
  const list = within(await screen.findByRole('region', { name: '等待中的訊息' }));
  return { ...view, list, onSendNow };
}

describe('messages a used-up limit of Codex’s keeps', () => {
  it('wait for its window, and say that it is Codex’s', async () => {
    const { list } = await kept({ window: 'five_hour', resetsAt: NOW + 2 * HOUR_MS });
    expect(list.getByText('Codex 的 5 小時額度用完了，上午11:00 恢復')).toBeVisible();
    expect(list.getByText('1 則訊息先留著，不會自動送出')).toBeVisible();
  });

  it('say nothing of a quota or a time where it may be the plan or the credits', async () => {
    const { list, user, onSendNow } = await kept({ window: null, resetsAt: null });
    expect(list.getByText('Codex 現在不能用')).toBeVisible();
    expect(list.getByText('1 則訊息先留著，不會自動送出')).toBeVisible();
    expect(list.queryByText(/額度/)).toBeNull();
    const send = list.getByRole('button', { name: '立即送出' });
    // A first move of the mouse, which a hover alone does not count as.
    await user.pointer({ target: document.body });
    await user.hover(send);
    expect(await screen.findByText('現在就送出，再試一次')).toBeInTheDocument();
    await user.click(send);
    expect(onSendNow).toHaveBeenCalledTimes(1);
  });
});
