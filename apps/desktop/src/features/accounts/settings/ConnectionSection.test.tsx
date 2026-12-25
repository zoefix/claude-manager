import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { fill, goThrough } from '@/features/proxies/proxyTestKit';
import { createMockConnection } from '@/ipc/mock';
import { type ProxyReport, rememberReport } from '@/ipc/proxyChecks';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountSettingsSheet } from '../AccountSettingsSheet';
import { ConnectionSection } from './ConnectionSection';

function Section({ id = ids.research }: { id?: string }) {
  const view = useInstanceById(id);
  return view ? <ConnectionSection view={view} /> : null;
}

describe('the account’s connection settings', () => {
  it('switches the account to a proxy added from its proxy menu', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    const proxy = await screen.findByRole('button', { name: /代理伺服器$/ });
    await user.click(proxy);
    await user.click(await screen.findByRole('option', { name: '新增代理伺服器…' }));
    const editor = await screen.findByRole('dialog');
    await user.type(within(editor).getByRole('textbox', { name: '名稱' }), 'Lisbon');
    await user.type(within(editor).getByRole('textbox', { name: '位址' }), '198.51.100.9');
    await user.click(within(editor).getByRole('button', { name: '新增' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(proxy).toHaveTextContent('Lisbon'));
    const proxies = await connection.client.call('proxy.list', null);
    const lisbon = proxies.find((candidate) => candidate.name === 'Lisbon');
    const research = await connection.client.call('instance.get', { instance: ids.research });
    expect(research.instance.proxyId).toBe(lisbon?.id);
    unmount();
    connection.dispose();
  });

  it('has a proxy added from its menu tested for its own agents, and shows that at once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.takeClaudeOut(4);
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    await user.click(await screen.findByRole('button', { name: /代理伺服器$/ }));
    await user.click(await screen.findByRole('option', { name: '新增代理伺服器…' }));
    const editor = within(await screen.findByRole('dialog'));
    await fill(user, editor.getByRole('textbox', { name: '名稱' }), 'Lisbon');
    // The server of a proxy that sends Claude another way than everybody else.
    await fill(user, editor.getByRole('textbox', { name: '位址' }), 'sg.example.net');
    await user.click(editor.getByRole('button', { name: '測試連線' }));
    const found = /^已連線 · 198\.51\.100\.77/;
    await editor.findByText(found, undefined, { timeout: 3000 });
    expect(call).toHaveBeenCalledWith(
      'proxy.testDraft',
      expect.objectContaining({ providers: ['codex'] }),
    );
    await user.click(editor.getByRole('button', { name: '新增' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByText(found)).toBeVisible();
    unmount();
    connection.dispose();
  });

  it('writes out the proxies gone through first, once there are any', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = renderWithProviders(<Section />, { connection });
    const proxy = await screen.findByRole('button', { name: /代理伺服器$/ });
    await waitFor(() => expect(proxy).toHaveTextContent('Taipei'));
    expect(screen.queryByText('先經過')).not.toBeInTheDocument();

    await act(() => goThrough(connection, ids.taipei, ids.tokyo));
    const row = (await screen.findByText('先經過')).closest('[data-layout]');
    expect(row).toHaveTextContent(/^先經過Tokyo 1$/);
    await act(() => goThrough(connection, ids.tokyo, ids.osaka));
    await waitFor(() => expect(row).toHaveTextContent('Osaka Home → Tokyo 1'));
    unmount();
  });

  it('keeps Linux off the LAN until asked, then lets it reach the LAN at once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    const lan = await screen.findByRole('switch', { name: '允許沙箱連到區網' });
    expect(lan).not.toBeChecked();
    expect(lan).toHaveAccessibleDescription(expect.stringContaining('請只對信任的帳號開啟'));
    lan.focus();
    await user.keyboard(' ');

    await waitFor(() => expect(lan).toBeChecked());
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { lanAccess: true },
    });
    const research = await connection.client.call('instance.get', { instance: ids.research });
    expect(research.instance.lanAccess).toBe(true);
    unmount();
    connection.dispose();
  });

  it('turns following on and off with the background service, which keeps it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<Section id={ids.personal} />, { connection });
    const follow = await screen.findByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    expect(follow).not.toBeChecked();
    expect(screen.getByText('目前：Asia/Tokyo · 中文（台灣）')).toBeVisible();

    follow.focus();
    await user.keyboard(' ');
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.personal,
      patch: { followProxyRegion: true },
    });
    await waitFor(() => expect(follow).toBeChecked());
    // Until its proxy has told where it comes out, the old time zone stands for nothing.
    expect(await screen.findByText('時區等代理連上後再定，用它出口所在地的')).toBeVisible();
    expect(
      await screen.findByText('目前：Asia/Tokyo · 日文（日本）', undefined, { timeout: 3000 }),
    ).toBeVisible();

    await user.keyboard(' ');
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.personal,
      patch: { followProxyRegion: false, timezone: 'Asia/Tokyo' },
    });
    await waitFor(() => expect(follow).not.toBeChecked());
    unmount();
    connection.dispose();
  }, 20_000);

  it('stops an account from an older version at the time zone shown, not its former one', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { client } = connection;
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    // Nobody said whether it follows: the background service went by the new proxy.
    await act(() =>
      client.call('instance.update', { id: ids.research, patch: { proxyId: ids.tokyo } }),
    );
    const shown = '目前：Asia/Tokyo · 中文（台灣）';
    expect(await screen.findByText(shown, undefined, { timeout: 3000 })).toBeVisible();
    const follow = screen.getByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    expect(follow).toBeChecked();
    follow.focus();
    await user.keyboard(' ');

    await waitFor(() => expect(follow).not.toBeChecked());
    expect(screen.getByText(shown)).toBeVisible();
    const { instance } = await client.call('instance.get', { instance: ids.research });
    expect(instance).toMatchObject({
      followProxyRegion: false,
      environment: { timezone: 'Asia/Tokyo' },
    });
    unmount();
    connection.dispose();
  }, 20_000);

  it('has whoever stops following before the proxy told anything choose the time zone', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.research}
        initialSection="connection"
      />,
      { connection },
    );
    // From an older version that never said: the background service follows for it.
    const follow = await screen.findByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    expect(follow).toBeChecked();
    follow.focus();
    await user.keyboard(' ');

    expect(await screen.findByRole('tabpanel', { name: '沙箱' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('combobox', { name: '時區' })).toHaveFocus());
    expect(call).not.toHaveBeenCalledWith('instance.update', expect.anything());
    unmount();
    connection.dispose();
  }, 20_000);

  it('sends connections from the LAN into Linux to the service ports', async () => {
    const { user, unmount } = renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.research}
        initialSection="connection"
      />,
    );
    const panel = await screen.findByRole('tabpanel', { name: '連線' });
    within(panel).getByRole('link', { name: '服務連接埠' }).focus();
    await user.keyboard('{Enter}');

    const ports = screen.getByRole('tab', { name: '服務連接埠' });
    expect(ports).toHaveAttribute('aria-selected', 'true');
    expect(ports).toHaveFocus();
    expect(await screen.findByRole('tabpanel', { name: '服務連接埠' })).toBeInTheDocument();
    unmount();
  });
});

describe('a proxy that sends sites different ways', () => {
  const SPLIT: ProxyReport = {
    state: 'healthy',
    exitIp: '198.51.100.138',
    country: 'US',
    isSplit: true,
    latencyMs: 100,
    checkedAt: '2026-10-15T00:00:00Z',
    error: null,
  };

  /** The settings of an account whose proxy was found as `report` says. */
  async function settingsWith(
    report: ProxyReport,
    id: string,
    proxyId: string,
    connection = createMockConnection({ live: false, latency: 0 }),
  ) {
    const { queryClient, unmount } = renderWithProviders(<Section id={id} />, { connection });
    const follow = await screen.findByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    act(() => rememberReport(queryClient, proxyId, report));
    await screen.findByText(/^已連線 · 198\.51\.100\.138/);
    return { follow, unmount };
  }

  it.each([
    ['following it', ids.research, ids.taipei, '出去，時區以 Claude 的為準'],
    ['with a time zone of its own', ids.personal, ids.osaka, '出去'],
  ])('shows an account %s where Claude comes out', async (_, id, proxyId, end) => {
    const { follow, unmount } = await settingsWith(SPLIT, id, proxyId);
    const sentence = `這個代理伺服器依網站分流：Claude 從美國${end}`;
    expect(screen.getByText(sentence)).toBeVisible();
    expect(follow).toHaveAccessibleDescription(expect.stringContaining(` ${sentence}`));
    unmount();
  });

  it.each([
    ['sends every site the same way', { ...SPLIT, isSplit: false }],
    ['has Claude come out in a country nobody knows', { ...SPLIT, country: null }],
  ])('has nothing to say when it %s', async (_, report) => {
    const { unmount } = await settingsWith(report, ids.research, ids.taipei);
    expect(screen.queryByText(/分流/)).not.toBeInTheDocument();
    unmount();
  });

  it('says nothing of Claude to an account with Codex alone', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.takeClaudeOut(4);
    const { unmount } = await settingsWith(SPLIT, ids.research, ids.taipei, connection);
    expect(screen.queryByText(/Claude/)).not.toBeInTheDocument();
    unmount();
  });

  it('shows once a test has found it', async () => {
    const { user, unmount } = renderWithProviders(<Section id={ids.clientA} />);
    await user.click(await screen.findByRole('button', { name: '測試連線' }));
    const found = /^這個代理伺服器依網站分流：Claude 從新加坡出去/;
    expect(await screen.findByText(found, undefined, { timeout: 3000 })).toBeVisible();
    unmount();
  });
});
