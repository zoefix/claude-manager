import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountSettingsSheet } from './AccountSettingsSheet';
import { ACCOUNT_SETTINGS_SECTIONS } from './accountSettingsSections';

describe('account settings', () => {
  it('lists every section, ending with moving the account', async () => {
    renderWithProviders(
      <AccountSettingsSheet isOpen onOpenChange={vi.fn()} instanceId={ids.work} />,
    );
    const tabs = await screen.findAllByRole('tab');
    expect(tabs).toHaveLength(ACCOUNT_SETTINGS_SECTIONS.length);
    expect(tabs.map((tab) => tab.textContent)).not.toContain('組織相容');
    expect(tabs.at(-1)?.textContent).toBe('帳號搬移');
  });

  it('has none on sharing conversations in an account with Codex alone', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.takeClaudeOut(1);
    renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.work}
        initialSection="conversations"
      />,
      { connection },
    );
    expect(await screen.findByRole('tabpanel', { name: '一般' })).toBeInTheDocument();
    const tabs = screen.getAllByRole('tab').map((tab) => tab.textContent);
    expect(tabs).toHaveLength(ACCOUNT_SETTINGS_SECTIONS.length - 1);
    expect(tabs).not.toContain('對話');
  });

  it('opens straight to the section it is asked for', async () => {
    renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.work}
        initialSection="transfer"
      />,
    );
    expect(await screen.findByRole('tabpanel', { name: '帳號搬移' })).toBeInTheDocument();
  });
});
