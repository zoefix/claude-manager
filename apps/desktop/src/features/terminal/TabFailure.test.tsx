// A tab that could not open, with its account as it is: why, and the one button that tries again.
import type { QueryClient } from '@tanstack/react-query';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { restartTab } from '@/features/claudeChat/chatStart';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import { ERROR_CODES, type ErrorCode, type InstanceView } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TabContent } from './TabContent';
import { TabFailure } from './TabFailure';
import { reconnectTerminal } from './terminalRegistry';
import { type TerminalTab, useTerminalStore } from './terminalStore';

vi.mock('./TerminalView', () => ({ TerminalView: () => <div data-testid="terminal" /> }));
vi.mock('./terminalRegistry', () => ({
  fitTerminal: vi.fn(),
  focusTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  inputTerminal: vi.fn(),
}));
vi.mock('@/features/claudeChat/chatStart', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/chatStart')>()),
  restartTab: vi.fn(async () => {}),
}));

const FOLDER = '/Users/me/Developer/app';
const RESEARCH_SLOT = 4;

/** Research's tab, with the account as it is now. */
function Shown({ id }: { id: string }) {
  const tab = useTerminalStore((state) => state.tabs[id]);
  const view = useInstanceById(ids.research);
  return tab && view ? <TabContent tab={tab} view={view} /> : null;
}

/** A tab of Research, which is stopped, that could not open for `code`. */
function failed(kind: 'claude' | 'shell', code: ErrorCode) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  const store = useTerminalStore.getState();
  const id = store.openTab(RESEARCH_SLOT, kind, FOLDER, { chat: kind === 'claude' });
  store.updateTab(id, { phase: 'failed', error: apiError(code, 'no answer') });
  const rendered = renderWithProviders(<Shown id={id} />, { connection });
  const calls = (method: string) => call.mock.calls.filter(([name]) => name === method);
  const change = (patch: Partial<TerminalTab>) =>
    act(() => useTerminalStore.getState().updateTab(id, patch));
  return { id, calls, change, ...rendered };
}

/** As if the person had started the account from its toolbar meanwhile. */
async function bringUp(queryClient: QueryClient) {
  await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  act(() => {
    queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
      list?.map((view) =>
        view.instance.id === ids.research
          ? { ...view, status: { ...view.status, state: { kind: 'running' } } }
          : view,
      ),
    );
  });
}

const buttonNames = () => screen.getAllByRole('button').map((button) => button.textContent);

afterEach(() => {
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
  vi.mocked(restartTab).mockClear();
  vi.mocked(reconnectTerminal).mockClear();
});

describe('a tab whose account did not start', () => {
  it.each<[ErrorCode, other: string, again: string]>([
    ['proxy_unreachable', '檢查代理伺服器', '再啟動一次'],
    ['vm_start_failed', '顯示記錄', '再啟動一次'],
    ['proxy_location_unknown', '自己選時區', '再試一次'],
    ['guest_unreachable', '顯示記錄', '重新啟動帳號'],
  ])('starts both with one button, over %s', async (code, other, again) => {
    const { id, user, calls, unmount } = failed('claude', code);
    const button = await screen.findByRole('button', { name: again });
    expect(button).toHaveAttribute('data-variant', 'primary');
    expect(buttonNames()).toEqual([other, again, '詳細資訊', '關閉']);

    await user.click(button);
    await waitFor(() =>
      expect(restartTab).toHaveBeenCalledExactlyOnceWith(
        expect.objectContaining({ id }),
        expect.objectContaining({ instance: ids.research }),
        { kind: 'claude', cwd: FOLDER },
        false,
      ),
    );
    // The conversation starts the account itself: started alone, it would be left behind.
    expect(calls('instance.start')).toEqual([]);
    expect(calls('instance.restart')).toEqual([]);
    unmount();
  });

  it('starts a shell the same way', async () => {
    const { id, user, calls, unmount } = failed('shell', 'proxy_unreachable');
    await user.click(await screen.findByRole('button', { name: '再啟動一次' }));
    await waitFor(() =>
      expect(reconnectTerminal).toHaveBeenCalledExactlyOnceWith(
        id,
        expect.objectContaining({ instance: ids.research }),
        { kind: 'shell', cwd: FOLDER },
      ),
    );
    expect(calls('instance.start')).toEqual([]);
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    unmount();
  });

  it('says that it is on its way, and starts once however often it is pressed', async () => {
    let answer = () => {};
    vi.mocked(restartTab).mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          answer = resolve;
        }),
    );
    const { user, unmount } = failed('claude', 'proxy_unreachable');
    const button = await screen.findByRole('button', { name: '再啟動一次' });
    await user.click(button);
    await waitFor(() => expect(button).toHaveAttribute('data-pending'));
    await user.click(button);
    expect(restartTab).toHaveBeenCalledOnce();
    answer();
    await waitFor(() => expect(button).not.toHaveAttribute('data-pending'));
    unmount();
  });

  it('says why it failed again, and gives the keyboard its way on', async () => {
    const { user, change, unmount } = failed('claude', 'proxy_location_unknown');
    await user.click(await screen.findByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    change({ phase: 'connecting', error: null });
    expect(await screen.findByText('正在連線…')).toBeInTheDocument();

    change({ phase: 'failed', error: apiError('vm_start_failed', 'no', { account: 'Research' }) });
    expect(screen.getByRole('alert')).toHaveTextContent('「Research」的沙箱無法啟動');
    // The button that had the keyboard went away with the last reason.
    expect(document.body).not.toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: '顯示記錄' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: '再啟動一次' })).toHaveFocus();
    unmount();
  });

  it('takes the keyboard from nothing else', async () => {
    const { change, unmount } = failed('claude', 'proxy_unreachable');
    await screen.findByRole('button', { name: '再啟動一次' });
    const elsewhere = document.body.appendChild(document.createElement('input'));
    elsewhere.focus();
    change({ error: apiError('vm_start_failed', 'no') });
    expect(elsewhere).toHaveFocus();
    elsewhere.remove();
    unmount();
  });
});

describe('a tab whose account runs by now', () => {
  it('only goes on, and says no more that it starts the account', async () => {
    const { user, queryClient, calls, unmount } = failed('claude', 'proxy_unreachable');
    const button = await screen.findByRole('button', { name: '再啟動一次' });
    await bringUp(queryClient);
    await waitFor(() => expect(button).toHaveTextContent('重試'));
    expect(buttonNames()).toEqual(['檢查代理伺服器', '重試', '詳細資訊', '關閉']);
    await user.click(button);
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(calls('instance.start')).toEqual([]);
    unmount();
  });

  it('keeps restarting it, which ends all that runs there, apart from trying again', async () => {
    const { user, queryClient, calls, unmount } = failed('claude', 'guest_unreachable');
    await screen.findByRole('button', { name: '重新啟動帳號' });
    await bringUp(queryClient);
    await user.click(await screen.findByRole('button', { name: '重試' }));
    await waitFor(() => expect(restartTab).toHaveBeenCalledOnce());
    expect(calls('instance.restart')).toEqual([]);

    await user.click(screen.getByRole('button', { name: '重新啟動帳號' }));
    expect(calls('instance.restart')).toHaveLength(1);
    expect(restartTab).toHaveBeenCalledOnce();
    unmount();
  });
});

describe('trying a tab again', () => {
  // Only the company can change that one.
  const codes = ERROR_CODES.filter((code) => code !== 'account_copy_restricted');

  it.each([
    ['is down', false],
    ['runs', true],
  ])(
    'is always one button while the account %s, whatever went wrong',
    async (_how, isUp) => {
      const onRetry = vi.fn();
      const { container, queryClient, unmount } = renderWithProviders(
        codes.map((code) => (
          <section key={code} data-code={code}>
            <TabFailure
              instanceId={ids.research}
              error={apiError(code, 'no')}
              isRetrying={false}
              onRetry={onRetry}
              onClose={() => {}}
            />
          </section>
        )),
      );
      const of = (code: ErrorCode) => container.querySelector(`[data-code="${code}"]`);
      await waitFor(() => expect(of('proxy_unreachable')).toHaveTextContent('再啟動一次'));
      if (isUp) {
        await bringUp(queryClient);
        await waitFor(() => expect(of('proxy_unreachable')).not.toHaveTextContent('再啟動一次'));
      }
      // Of an account that runs, 「重新啟動帳號」 is another matter.
      const again = new Set(['重試', '再啟動一次', '再試一次', ...(isUp ? [] : ['重新啟動帳號'])]);
      for (const code of codes) {
        const buttons = [...(of(code)?.querySelectorAll('button') ?? [])];
        const found = buttons.filter((button) => again.has(button.textContent ?? ''));
        expect(found, code).toHaveLength(1);
        for (const button of found) fireEvent.click(button);
      }
      expect(onRetry).toHaveBeenCalledTimes(codes.length);
      unmount();
      // It draws every error there is at once, which a busy computer takes a while over.
    },
    30_000,
  );
});
