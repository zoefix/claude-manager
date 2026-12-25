import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { ClaudeEngine } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import type { SessionEngine } from '../chatModel';
import { useChatStore } from '../chatStore';
import { patchChat, setRunning, showChat } from '../chatTestKit';
import { setEngine } from '../viewer/daemonChat';
import { EnginePicker } from './EnginePicker';

vi.mock('../viewer/daemonChat', async (original) => ({
  ...(await original<typeof import('../viewer/daemonChat')>()),
  setEngine: vi.fn(async () => ({ key: 'k1' })),
}));

let tab = '';
let dispose: (() => void) | null = null;

function Picker() {
  const [isOpen, setOpen] = useState(false);
  return <EnginePicker tabId={tab} isOpen={isOpen} onOpenChange={setOpen} />;
}

const engine = (inUse: ClaudeEngine, patch: Partial<SessionEngine> = {}): SessionEngine => ({
  choice: null,
  inUse,
  isSwitching: false,
  ...patch,
});

function open(which: MockEngineCase, shown: SessionEngine | null = engine('cli')) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, which);
  showChat(tab, { engine: shown });
  const view = renderWithProviders(<Picker />, { connection });
  dispose = view.unmount;
  return view;
}

const control = (name: string) => screen.findByRole('button', { name: `對話引擎：${name}` });
const row = (name: string) => screen.findByRole('menuitemradio', { name });

beforeEach(() => {
  tab = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
  vi.mocked(setEngine).mockClear();
  vi.mocked(setEngine).mockResolvedValue({ key: 'k1' });
});

afterEach(() => {
  dispose?.();
  dispose = null;
  toastQueue.clear();
  useChatStore.getState().remove(tab);
  useTerminalStore.getState().closeTab(tab);
});

describe('the engine a conversation works with', () => {
  it('is said where there are two to choose between, with whose each is', async () => {
    const { user } = open('both');
    await user.click(await control('CLI'));
    expect(await row('CLI')).toBeChecked();
    expect(await row('CLI')).toHaveAccessibleDescription('hello@example.net');
    expect(await row('桌面版')).toHaveAccessibleDescription('studio@example.com');
    expect(within(await row('CLI')).getByText('帳號預設')).toBeInTheDocument();
  });

  it.each(['cliOnly', 'same', 'nobody'] as const)(
    'is not said when there is none: %s',
    async (which) => {
      const { queryClient } = open(which);
      await waitFor(() => expect(queryClient.isFetching()).toBe(0));
      expect(screen.queryByRole('button', { name: /^對話引擎/ })).toBeNull();
    },
  );

  it('is not said in a conversation with Codex, which neither is a way to sign in to', async () => {
    useTerminalStore.getState().updateTab(tab, { provider: 'codex' });
    const { queryClient } = open('both');
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.queryByRole('button', { name: /^對話引擎/ })).toBeNull();
  });

  it('is said when it is not the obvious one', async () => {
    open('cliOnly', engine('desktop', { choice: 'desktop' }));
    expect(await control('桌面版')).toBeVisible();
  });
});

describe('choosing the other', () => {
  it('goes on at once while nothing was said, and is the tab’s once it runs there', async () => {
    const { user } = open('both');
    await user.click(await control('CLI'));
    await user.click(await row('桌面版'));
    expect(setEngine).toHaveBeenCalledWith(tab, 'desktop');
    expect(useTerminalStore.getState().tabs[tab]?.engine).toBeUndefined();
    act(() => patchChat(tab, { engine: engine('cli', { choice: 'desktop', isSwitching: true }) }));
    expect(useTerminalStore.getState().tabs[tab]?.engine).toBeUndefined();
    act(() => patchChat(tab, { engine: engine('desktop', { choice: 'desktop' }) }));
    await waitFor(() => expect(useTerminalStore.getState().tabs[tab]?.engine).toBe('desktop'));
  });

  it('follows the account again when it goes back to the account’s own', async () => {
    const { user } = open('both', engine('desktop', { choice: 'desktop' }));
    await user.click(await control('桌面版'));
    await user.click(await row('CLI'));
    expect(setEngine).toHaveBeenCalledWith(tab, null);
  });

  it('asks first once something was said: the conversation starts again and goes on', async () => {
    const { user } = open('both');
    act(() => setRunning(tab, true));
    await user.click(await control('CLI'));
    await user.click(await row('桌面版'));
    const ask = await screen.findByRole('alertdialog', { name: '改用桌面版繼續這段對話？' });
    expect(within(ask).getByText(/studio@example\.com 重新啟動，接續同一段對話/)).toBeVisible();
    expect(setEngine).not.toHaveBeenCalled();
    await user.click(within(ask).getByRole('button', { name: '改用' }));
    expect(setEngine).toHaveBeenCalledWith(tab, 'desktop');
  });

  it('shows where it is going until the conversation runs there', async () => {
    const { user } = open('both');
    await control('CLI');
    act(() => patchChat(tab, { engine: engine('cli', { choice: 'desktop', isSwitching: true }) }));
    const busy = await screen.findByRole('button', { name: '正在改用桌面版…' });
    expect(busy).toHaveAttribute('data-switching');
    await user.click(busy);
    expect(await row('CLI')).toHaveAttribute('aria-disabled', 'true');
    await user.keyboard('{Escape}');
    act(() => patchChat(tab, { engine: engine('desktop', { choice: 'desktop' }) }));
    expect(await control('桌面版')).not.toHaveAttribute('data-switching');
  });

  it('asks for the authorization first, then goes on with it', async () => {
    const { user } = open('bothUnauthorized');
    await user.click(await control('CLI'));
    expect(await row('桌面版')).toHaveAccessibleDescription('要授權一次');
    await user.click(await row('桌面版'));
    expect(setEngine).not.toHaveBeenCalled();
    const sheet = await screen.findByRole('dialog', { name: '授權桌面版的帳號' });
    await user.type(await within(sheet).findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
    await waitFor(() => expect(setEngine).toHaveBeenCalledWith(tab, 'desktop'));
  });

  it('says why it could not', async () => {
    vi.mocked(setEngine).mockResolvedValue({ error: apiError('busy', 'not now') });
    const { user } = open('both');
    await user.click(await control('CLI'));
    await user.click(await row('桌面版'));
    expect(await screen.findByRole('alertdialog')).toBeVisible();
    expect(useTerminalStore.getState().tabs[tab]?.engine).toBeUndefined();
  });

  it('authorizes when the daemon found it missing only now', async () => {
    vi.mocked(setEngine).mockResolvedValue({
      error: apiError('engine_not_authorized', 'no', { engine: 'desktop' }),
    });
    const { user } = open('both');
    await user.click(await control('CLI'));
    await user.click(await row('桌面版'));
    expect(await screen.findByRole('dialog', { name: '授權桌面版的帳號' })).toBeVisible();
  });
});
