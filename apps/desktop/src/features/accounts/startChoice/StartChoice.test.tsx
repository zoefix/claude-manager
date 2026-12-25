import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { getUiPreferences, setStartWith } from '@/app/uiPreferences';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { WorkspaceEmpty } from '@/features/workspace/WorkspaceEmpty';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OverviewPage } from '../OverviewPage';
import {
  findChooser,
  liveTab,
  OpenDialog,
  resetStartChoice,
  shellWith,
} from './startChoiceTestKit';
import { useStartAccount } from './useStartAccount';

afterEach(resetStartChoice);

async function pressStart(name: string, user: { click: (element: Element) => Promise<void> }) {
  const link = await screen.findByRole('link', { name: new RegExp(`^${name}`) });
  const row = link.closest('li');
  if (!row) throw new Error(`Missing the row of ${name}`);
  await user.click(within(row).getByRole('button', { name: '啟動' }));
}

describe('starting an account without Claude', () => {
  it.each([undefined, 'desktop', 'terminal'] as const)(
    'asks nothing, as there is one side to it (it remembered: %s)',
    async (remembered) => {
      const { bridge, connection, calls } = shellWith();
      connection.scenarios.codex.takeClaudeOut(4);
      if (remembered) setStartWith(ids.research, remembered);
      const { user, router, unmount } = renderWithProviders(<OverviewPage />, { connection });
      await pressStart('Research', user);
      await waitFor(() =>
        expect(calls('instance.start')).toEqual([
          ['instance.start', { instance: ids.research, wait: false }],
        ]),
      );
      expect(screen.queryByRole('dialog')).toBeNull();
      expect(bridge.open).not.toHaveBeenCalled();
      expect(router.state.location.pathname).not.toBe('/accounts/4');
      unmount();
    },
  );
});

describe('starting an account that asks each time', () => {
  it('offers 桌面版 and 終端機版, the lighter one chosen, and starts the one picked', async () => {
    const { bridge, connection, calls } = shellWith();
    const { user, router, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);

    const chooser = await findChooser('Research');
    const desktop = within(chooser).getByRole('radio', { name: '桌面版' });
    const terminal = within(chooser).getByRole('radio', { name: '終端機版' });
    expect(desktop).toHaveAccessibleDescription(
      'Claude 官方桌面 App，含聊天與程式碼分頁 在這個帳號的沙箱裡開啟',
    );
    expect(terminal).toHaveAccessibleDescription(
      '在 Claude Manager 裡開對話，啟動快、最省資源 啟動後在這裡新增 Claude 對話或 Shell',
    );
    expect(terminal).toBeChecked();
    expect(terminal).toHaveFocus();
    // Nothing runs until the person answers.
    expect(calls('instance.start')).toHaveLength(0);

    await user.click(within(chooser).getByRole('button', { name: '啟動' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls('instance.start')).toEqual([
      ['instance.start', { instance: ids.research, wait: false }],
    ]);
    // 終端機版 lives in the account's workspace, which comes on screen.
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/4'));
    expect(bridge.open).not.toHaveBeenCalled();
    expect(getUiPreferences().startWith).toEqual({});
    unmount();
  });

  it('moves between the cards with the arrows, starts with Return and leaves with Esc', async () => {
    const { bridge, connection, calls } = shellWith();
    const { user, router, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);
    let chooser = await findChooser('Research');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls('instance.start')).toHaveLength(0);

    await pressStart('Research', user);
    chooser = await findChooser('Research');
    await waitFor(() =>
      expect(within(chooser).getByRole('radio', { name: '終端機版' })).toHaveFocus(),
    );
    await user.keyboard('{ArrowLeft}');
    expect(within(chooser).getByRole('radio', { name: '桌面版' })).toBeChecked();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(bridge.open).toHaveBeenCalledWith(ids.research));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // Opening 桌面版 starts the account itself; the overview stays where it was.
    expect(calls('instance.start')).toHaveLength(0);
    expect(router.state.location.pathname).toBe('/');
    unmount();
  });

  it('remembers the choice for the account when asked to, and asks no more', async () => {
    const { bridge, connection } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);
    const chooser = await findChooser('Research');
    await user.click(within(chooser).getByRole('radio', { name: '桌面版' }));
    await user.click(within(chooser).getByRole('checkbox', { name: /記住這個帳號的選擇/ }));
    await user.click(within(chooser).getByRole('button', { name: '啟動' }));
    await waitFor(() => expect(bridge.open).toHaveBeenCalledTimes(1));
    expect(getUiPreferences().startWith).toEqual({ [ids.research]: 'desktop' });
    unmount();
  });
});

describe('starting an account that remembers its side', () => {
  it('opens 桌面版 without asking', async () => {
    setStartWith(ids.research, 'desktop');
    const { bridge, connection, calls } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);
    await waitFor(() => expect(bridge.open).toHaveBeenCalledWith(ids.research));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(calls('instance.start')).toHaveLength(0);
    unmount();
  });

  it('asks before 桌面版 while conversations of the account still run here', async () => {
    setStartWith(ids.research, 'desktop');
    const { bridge, connection } = shellWith();
    liveTab(4);
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);
    const reminder = await screen.findByRole('alertdialog', { name: '終端機版正在使用中' });
    expect(bridge.open).not.toHaveBeenCalled();
    await user.click(within(reminder).getByRole('button', { name: '仍要開桌面版' }));
    await waitFor(() => expect(bridge.open).toHaveBeenCalledWith(ids.research));
    unmount();
  });

  it('starts 終端機版 and shows its workspace without asking', async () => {
    setStartWith(ids.research, 'terminal');
    const { bridge, connection, calls } = shellWith();
    const { user, router, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);
    await waitFor(() => expect(calls('instance.start')).toHaveLength(1));
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/4'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(bridge.open).not.toHaveBeenCalled();
    unmount();
  });
});

describe('the 桌面版 card', () => {
  it('can’t be picked while 桌面版 is on its way, and says so', async () => {
    const { connection, send } = shellWith();
    const { unmount } = renderWithProviders(<OpenDialog instanceId={ids.research} />, {
      connection,
    });
    const chooser = await findChooser('Research');
    await send({ instance: ids.research, phase: 'opening' });
    const desktop = within(chooser).getByRole('radio', { name: '桌面版' });
    expect(desktop).toBeDisabled();
    expect(desktop).toHaveAccessibleDescription(expect.stringContaining('桌面版正在開啟…'));
    // The arrows skip it, so the group itself says why.
    expect(within(chooser).getByRole('radiogroup')).toHaveAccessibleDescription('桌面版正在開啟…');
    expect(within(chooser).getByRole('radio', { name: '終端機版' })).toBeChecked();
    unmount();
  });

  it('tells a company seat to sign in with the account, and can still be picked', async () => {
    const { connection } = shellWith();
    const { unmount } = renderWithProviders(<OpenDialog instanceId={ids.work} />, {
      connection,
    });
    const chooser = await findChooser('Work');
    const desktop = within(chooser).getByRole('radio', { name: '桌面版' });
    expect(desktop).toBeEnabled();
    expect(desktop).toHaveAccessibleDescription(expect.stringContaining('請用這個帳號登入'));
    unmount();
  });

  it('is never offered where 桌面版 can’t show: Start only starts the sandbox', async () => {
    const { connection, calls } = shellWith({ isSupported: false });
    const { user, router, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await pressStart('Research', user);
    await waitFor(() => expect(calls('instance.start')).toHaveLength(1));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(router.state.location.pathname).toBe('/');
    unmount();
  });
});

describe('starts the person did not ask a side for', () => {
  it('never ask: a conversation that starts the account goes on as it always has', async () => {
    const { bridge, connection, calls } = shellWith();
    const { user, unmount } = renderWithProviders(
      <WorkspaceEmpty view={sampleInstance('research')} />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '新增 Claude 對話' }));
    await waitFor(() =>
      expect(Object.values(useTerminalStore.getState().tabs)).toMatchObject([
        { slot: 4, kind: 'claude' },
      ]),
    );
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(calls('instance.start')).toHaveLength(0);
    expect(bridge.open).not.toHaveBeenCalled();
    unmount();
  });

  it('never ask: Restart restarts', async () => {
    const { bridge, connection, calls } = shellWith();
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    await user.click(await screen.findByRole('button', { name: 'Personal 的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '重新啟動' }));
    await waitFor(() => expect(calls('instance.restart')).toHaveLength(1));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(bridge.open).not.toHaveBeenCalled();
    unmount();
  });

  it('never ask from a conversation’s own notice: 「再啟動一次」 only starts its sandbox', async () => {
    const { bridge, connection, calls } = shellWith();
    const { user, unmount } = renderWithProviders(
      <ErrorNotice
        error={{
          code: 'proxy_unreachable',
          message: 'the proxy did not answer',
          params: { proxy: 'Taipei' },
        }}
        instanceId={ids.research}
        sandboxOnly
      />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '再啟動一次' }));
    await waitFor(() => expect(calls('instance.start')).toHaveLength(1));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(bridge.open).not.toHaveBeenCalled();
    unmount();
  });

  it('never ask an account that started meanwhile, whatever the caller last saw', async () => {
    const { connection, calls } = shellWith();
    const stale: InstanceView = sampleInstance('research');
    function StartWhatWasSeen() {
      const starter = useStartAccount();
      useInstances();
      return <button type="button" onClick={() => starter.start(stale, () => {})} />;
    }
    const { user, queryClient, unmount } = renderWithProviders(<StartWhatWasSeen />, {
      connection,
    });
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.instances)).toBeDefined());
    queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
      list?.map((view) =>
        view.instance.id === ids.research
          ? { ...view, status: { ...view.status, state: { kind: 'running' } } }
          : view,
      ),
    );
    await user.click(screen.getByRole('button'));
    await waitFor(() => expect(calls('instance.start')).toHaveLength(1));
    expect(screen.queryByRole('dialog')).toBeNull();
    unmount();
  });

  it('ask when the person presses 「再啟動一次」 on a failed start', async () => {
    const { connection } = shellWith();
    const { user, unmount } = renderWithProviders(
      <ErrorNotice
        error={{
          code: 'proxy_unreachable',
          message: 'the proxy did not answer',
          params: { proxy: 'Taipei' },
        }}
        instanceId={ids.research}
      />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '再啟動一次' }));
    expect(await findChooser('Research')).toBeVisible();
    unmount();
  });
});
