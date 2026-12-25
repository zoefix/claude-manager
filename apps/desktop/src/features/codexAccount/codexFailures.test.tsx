// A conversation that could not open for something of Codex's: why, and the one button that helps.
import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TabFailure } from '@/features/terminal/TabFailure';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { ApiError } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  const { order, closeTab } = useTerminalStore.getState();
  for (const id of Object.values(order).flat()) closeTab(id);
});

function fail(error: ApiError, which: MockCodexCase) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(2, which);
  const onRetry = vi.fn();
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(
    <TabFailure
      instanceId={ids.personal}
      error={error}
      isRetrying={false}
      onRetry={onRetry}
      onClose={() => {}}
    />,
    { connection },
  );
  dispose = rendered.unmount;
  return { ...rendered, onRetry, call };
}

const buttons = () =>
  screen
    .getAllByRole('button')
    .map((button) => button.textContent)
    .filter((text) => text !== '詳細資訊' && text !== '關閉');

describe('a conversation with Codex that could not open', () => {
  it('while it is not installed, leads to how far that is', async () => {
    const { user } = fail(apiError('codex_not_installed', 'codex is missing'), 'installing');
    expect(await screen.findByText(/Codex 還沒裝好/)).toBeVisible();
    await user.click(await screen.findByRole('button', { name: '看安裝進度' }));
    const settings = within(await screen.findByRole('dialog'));
    expect(await settings.findByRole('progressbar', { name: 'Codex 的安裝進度' })).toBeVisible();
  });

  it('while nobody is signed in, signs in right there and then goes on by itself', async () => {
    const { user, onRetry } = fail(apiError('codex_signed_out', 'signed out'), 'ended');
    expect(await screen.findByText(/Codex 需要.*登入/)).toBeVisible();
    await user.click(await screen.findByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
    expect(onRetry).not.toHaveBeenCalled();
    await waitFor(() => expect(onRetry).toHaveBeenCalledTimes(1));
  });

  it.each([
    ['codex_not_installed', '看安裝進度'],
    ['codex_signed_out', '登入 Codex'],
    ['codex_settings_broken', '打開終端機去改'],
    ['codex_server_failed', '重試'],
  ] as const)('has what helps last, and tries again with one button (%s)', async (code, best) => {
    fail(apiError(code, 'no'), 'signedIn');
    await screen.findByRole('button', { name: best });
    expect(buttons().at(-1)).toBe(best);
    expect(buttons().filter((text) => text === '重試')).toHaveLength(1);
  });

  it('for a service that did not start, tries again', async () => {
    const { user, onRetry } = fail(apiError('codex_server_failed', 'no answer'), 'signedIn');
    expect(await screen.findByText(/Codex 沒有啟動成功/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it('for a server the folder has too, only tries again', async () => {
    const params = { server: 'notes', reason: 'in `mcp_servers.notes`' };
    const { user, onRetry } = fail(apiError('codex_settings_broken', 'no', params), 'signedIn');
    expect(await screen.findByText(/這個資料夾自己的.*「notes」/)).toBeVisible();
    expect(buttons()).toEqual(['重試']);
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it('for the person’s own settings, shows Codex’s words as they are and opens a terminal', async () => {
    const reason = '/home/claude/.codex/config.toml:12:1: invalid transport';
    const { user, call, router } = fail(
      apiError('codex_settings_broken', 'failed to load configuration', { reason }),
      'signedIn',
    );
    expect(await screen.findByText(new RegExp(reason.replaceAll('.', '\\.')))).toBeVisible();
    await user.click(await screen.findByRole('button', { name: '打開終端機去改' }));
    expect(call).toHaveBeenCalledWith('folder.workspace', { instance: ids.personal });
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts/2'));
    const { tabs, active } = useTerminalStore.getState();
    expect(tabs[active[2] ?? '']).toMatchObject({ kind: 'shell', slot: 2 });
  });
});
