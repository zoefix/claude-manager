// Codex's conversations get only the tools of an account's plugins. Whoever picks the accounts
// for one reads it there, once an account with Codex is among them.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { InstallSheet } from '@/features/store/install/InstallSheet';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './installed/InstalledPlugins';

const NOTE = '在 Codex 的對話裡，插件只有工具能用；技能和斜線指令只在 Claude 的對話裡有。';

/** Personal has Codex beside Claude; the other accounts have Claude alone. */
async function connect() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const add = { instance: ids.personal, provider: 'codex' } as const;
  await connection.client.call('instance.addProvider', add);
  return connection;
}

describe('what a plugin gives Codex', () => {
  it('is said while the plugin is being installed to an account with it', async () => {
    const connection = await connect();
    const { user, unmount } = renderWithProviders(
      <InstallSheet slug="mcp-installer" name="MCP 一鍵安裝" isOpen onOpenChange={() => {}} />,
      { connection },
    );
    const accounts = await screen.findByRole(
      'region',
      { name: '安裝到哪些帳號' },
      { timeout: 3000 },
    );
    await user.click(within(accounts).getByRole('checkbox', { name: /Work/ }));
    expect(within(accounts).queryByText(NOTE)).toBeNull();
    await user.click(within(accounts).getByRole('checkbox', { name: /Personal/ }));
    expect(within(accounts).getByText(NOTE)).toBeInTheDocument();
    await user.click(within(accounts).getByRole('checkbox', { name: /Personal/ }));
    expect(within(accounts).queryByText(NOTE)).toBeNull();
    unmount();
  });

  it('is said where the accounts of an installed one are chosen', async () => {
    const connection = await connect();
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    await user.click(await screen.findByRole('button', { name: '「額度雷達」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '管理帳號…' }));
    const sheet = await screen.findByRole('dialog', { name: '「額度雷達」用在哪些帳號' });
    expect(within(sheet).queryByText(NOTE)).toBeNull();
    await user.click(within(sheet).getByRole('checkbox', { name: /Personal/ }));
    expect(within(sheet).getByText(NOTE)).toBeInTheDocument();
    unmount();
  });
});
