import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { Sidebar } from '@/app/Sidebar';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { ProxyCapsule } from '@/features/workspace/ProxyCapsule';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import {
  forgetProxyReport,
  type ProxyReport,
  type ProxyReports,
  rememberReport,
} from '@/ipc/proxyChecks';
import { useInstanceById } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, InstanceView } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountProxyLine } from './AccountProxyLine';
import { describeAccountError } from './hiddenProxy';
import { ConnectionSection } from './settings/ConnectionSection';

/**
 * Work's proxy is the company's: a hidden copy of Tokyo 1. Nothing about Work may show what it
 * is, where it is, or where it comes out.
 */
const HIDDEN = /Tokyo 1|tokyo1\.example\.net|203\.0\.113\.7/;
const NOTE = '代理由公司管理，如需更換請聯絡管理員';
const REMOTE = '公司可能會從遠端更換這個帳號的代理';

function quietConnection(): MockConnection {
  return createMockConnection({ live: false, latency: 0 });
}

async function viewOf(connection: MockConnection, id: string): Promise<InstanceView> {
  return connection.client.call('instance.get', { instance: id });
}

/** Research before the company set its proxy: managed, and without one. */
async function withAwaitingAccount(): Promise<{ connection: MockConnection; view: InstanceView }> {
  const connection = quietConnection();
  connection.scenarios.manageWithoutProxy(4);
  return { connection, view: await viewOf(connection, ids.research) };
}

function Connection({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? <ConnectionSection view={view} /> : null;
}

const down: ProxyReport = {
  state: 'down',
  exitIp: null,
  country: null,
  latencyMs: null,
  checkedAt: '2026-11-16T00:00:00Z',
  error: { code: 'proxy_unreachable', message: 'could not connect', params: { proxy: 'x' } },
};

describe('an account whose proxy the company manages', () => {
  it('says so in its settings instead of offering a proxy, and still tests the connection', async () => {
    const connection = quietConnection();
    const { user, unmount, container } = renderWithProviders(<Connection id={ids.work} />, {
      connection,
    });

    expect(await screen.findByText(NOTE)).toBeInTheDocument();
    expect(screen.getByText(REMOTE)).toBeInTheDocument();
    expect(screen.getByText('公司代理伺服器')).toBeInTheDocument();
    // No picker, nothing missing, and nothing of the proxy itself.
    expect(screen.queryByRole('button', { name: /代理伺服器$/ })).toBeNull();
    expect(screen.queryByText('沒有代理伺服器')).toBeNull();
    expect(container).not.toHaveTextContent(HIDDEN);
    // Which protocol it speaks is the company's to know too.
    expect(container).not.toHaveTextContent(/SOCKS5|VLESS|Hysteria/);

    await user.click(screen.getByRole('button', { name: '測試連線' }));
    // The mock takes up to 1.2 seconds to test, as a real proxy might.
    expect(await screen.findByText(/^已連線 · 日本 · /, {}, { timeout: 3000 })).toBeInTheDocument();
    expect(container).not.toHaveTextContent(HIDDEN);
    unmount();
  });

  it('names the company proxy in the overview, never its name, address or exit IP', async () => {
    const connection = quietConnection();
    const view = await viewOf(connection, ids.work);
    const { container, queryClient, unmount } = renderWithProviders(
      <AccountProxyLine view={view} />,
      { connection },
    );
    expect(await screen.findByText('公司代理伺服器')).toBeInTheDocument();
    expect(screen.queryByText('沒有代理伺服器')).toBeNull();
    expect(container).not.toHaveTextContent(/SOCKS5|VLESS|Hysteria/);

    // A test that found no country leaves the place out rather than the exit IP in.
    await act(async () =>
      rememberReport(queryClient, ids.companyTokyo, {
        state: 'healthy',
        exitIp: '203.0.113.7',
        country: null,
        latencyMs: 84,
        checkedAt: new Date().toISOString(),
        error: null,
      }),
    );
    await waitFor(() => expect(container).toHaveTextContent('84 毫秒'));
    expect(container).not.toHaveTextContent(HIDDEN);
    expect(container.querySelector('[title]')).toBeNull();
    unmount();
  });

  it('shows how the proxy does in the workspace, with no address and nothing to change', async () => {
    const connection = quietConnection();
    const view = await viewOf(connection, ids.work);
    const { user, unmount } = renderWithProviders(<ProxyCapsule view={view} />, { connection });

    await user.click(await screen.findByRole('button', { name: /^代理伺服器 公司代理伺服器：/ }));
    const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
    expect(within(details).queryByText('位址')).toBeNull();
    expect(within(details).queryByRole('button', { name: '變更代理伺服器…' })).toBeNull();
    expect(within(details).getByText(NOTE)).toBeInTheDocument();
    expect(within(details).getByText(REMOTE)).toBeInTheDocument();
    expect(details).not.toHaveTextContent(HIDDEN);

    await user.click(within(details).getByRole('button', { name: '測試連線' }));
    // Where it is shows; its exit address, most often the proxy's own, does not.
    await waitFor(() => expect(details).toHaveTextContent('日本'), { timeout: 3000 });
    expect(within(details).queryByText('對外 IP')).toBeNull();
    await user.click(within(details).getByRole('button', { name: '位置與時區' }));
    // Nor does a correction, which would be made for that address.
    expect(within(details).queryByRole('button', { name: '修正城市…' })).toBeNull();
    expect(details).not.toHaveTextContent(HIDDEN);
    unmount();
  });

  it('keeps the proxies page out of it when the company proxy fails', async () => {
    const { queryClient, unmount } = renderWithProviders(<Sidebar isHidden={false} />);
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    await within(nav).findByRole('link', { name: /^Work，/ });
    const proxies = within(nav).getByRole('link', { name: /^代理伺服器/ });

    // A proxy on that page asks for attention…
    await act(async () => {
      rememberReport(queryClient, ids.companyTokyo, down);
      rememberReport(queryClient, ids.taipei, down);
    });
    await waitFor(() => expect(proxies).toHaveTextContent('需要處理'));
    // …the company's, failing alone, does not.
    await act(async () => forgetProxyReport(queryClient, ids.taipei));
    await waitFor(() => expect(proxies).not.toHaveTextContent('需要處理'));
    expect(queryClient.getQueryData<ProxyReports>(queryKeys.proxyReports)?.[ids.companyTokyo]).toBe(
      down,
    );
    unmount();
  });

  it('explains proxy errors without sending the person to proxy settings', async () => {
    // The daemon names the copy as the person named their own proxy, which is on the list.
    const refused: ApiError = {
      code: 'proxy_auth_failed',
      message: 'the proxy rejected the credentials',
      params: { proxy: 'Tokyo 1' },
    };
    const { container, unmount } = renderWithProviders(
      <>
        <ErrorNotice error={refused} instanceId={ids.work} />
        <ErrorNotice error={{ ...refused, code: 'proxy_unreachable' }} instanceId={ids.work} />
      </>,
    );

    expect(
      await screen.findByText('代理伺服器「公司代理伺服器」拒絕了使用者名稱或密碼'),
    ).toBeInTheDocument();
    expect(screen.getAllByText('這個代理由公司管理，請聯絡管理員。')).toHaveLength(2);
    for (const name of ['編輯代理伺服器', '選擇代理伺服器', '檢查代理伺服器']) {
      expect(screen.queryByRole('button', { name })).toBeNull();
    }
    // Starting again is still worth a try.
    expect(screen.getByRole('button', { name: '再啟動一次' })).toBeInTheDocument();
    expect(container).not.toHaveTextContent(HIDDEN);
    unmount();
  });

  it('is refused a different proxy, and its proxy is never listed', async () => {
    const connection = quietConnection();
    await expect(
      connection.client.call('instance.update', {
        id: ids.work,
        patch: { proxyId: ids.tokyo },
      }),
    ).rejects.toMatchObject({ apiError: { code: 'proxy_managed' } });
    const listed = await connection.client.call('proxy.list', null);
    expect(listed.map((proxy) => proxy.id)).not.toContain(ids.companyTokyo);
    // The person's own Tokyo 1 stays for other accounts…
    expect(listed.map((proxy) => proxy.id)).toContain(ids.tokyo);
    // …while the copy is no one else's to pick.
    await expect(
      connection.client.call('instance.update', {
        id: ids.research,
        patch: { proxyId: ids.companyTokyo },
      }),
    ).rejects.toMatchObject({ apiError: { code: 'not_found' } });
    connection.dispose();
  });
});

describe('an account whose proxy the company manages, before it set one', () => {
  it('says there is none in its settings, with nothing to pick or test', async () => {
    const { connection } = await withAwaitingAccount();
    const { unmount } = renderWithProviders(<Connection id={ids.research} />, { connection });

    expect(await screen.findByText(NOTE)).toBeInTheDocument();
    expect(screen.getByText(REMOTE)).toBeInTheDocument();
    expect(screen.getByText('沒有代理伺服器')).toBeInTheDocument();
    expect(screen.queryByText('公司代理伺服器')).toBeNull();
    expect(screen.queryByRole('button', { name: /代理伺服器$/ })).toBeNull();
    expect(screen.queryByRole('button', { name: '測試連線' })).toBeNull();
    expect(screen.queryByText('連線狀態')).toBeNull();
    unmount();
  });

  it('says so in the overview, as the company’s', async () => {
    const { connection, view } = await withAwaitingAccount();
    const { unmount } = renderWithProviders(<AccountProxyLine view={view} />, { connection });
    expect(await screen.findByText('沒有代理伺服器')).toBeInTheDocument();
    expect(screen.getByText('由公司管理')).toBeInTheDocument();
    expect(screen.queryByText('公司代理伺服器')).toBeNull();
    unmount();
  });

  it('explains itself in the workspace instead of sending the person to pick a proxy', async () => {
    const { connection, view } = await withAwaitingAccount();
    const { user, unmount } = renderWithProviders(<ProxyCapsule view={view} />, { connection });

    await user.click(await screen.findByRole('button', { name: '沒有代理伺服器，由公司管理' }));
    const details = await screen.findByRole('dialog', { name: '代理伺服器詳細資訊' });
    expect(within(details).getByRole('heading', { name: '沒有代理伺服器' })).toBeInTheDocument();
    expect(within(details).getByText(NOTE)).toBeInTheDocument();
    expect(within(details).getByText(REMOTE)).toBeInTheDocument();
    for (const name of ['測試連線', '變更代理伺服器…']) {
      expect(within(details).queryByRole('button', { name })).toBeNull();
    }
    // Not the account's settings, where there is nothing to pick either.
    expect(screen.getAllByRole('dialog')).toHaveLength(1);
    unmount();
  });

  it('points to the administrator if the account can’t start without one', async () => {
    const { connection } = await withAwaitingAccount();
    const notSet: ApiError = {
      code: 'proxy_not_set',
      message: 'the account has no proxy',
      params: { account: 'claude4' },
    };
    const { unmount } = renderWithProviders(
      <ErrorNotice error={notSet} instanceId={ids.research} />,
      { connection },
    );
    expect(await screen.findByText('代理由公司管理，請聯絡管理員設定。')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '選擇代理伺服器' })).toBeNull();
    unmount();
  });

  it('is refused a proxy of the person’s', async () => {
    const { connection } = await withAwaitingAccount();
    await expect(
      connection.client.call('instance.update', {
        id: ids.research,
        patch: { proxyId: ids.taipei },
      }),
    ).rejects.toMatchObject({ apiError: { code: 'proxy_managed' } });
    connection.dispose();
  });
});

describe('an account the company delivers', () => {
  it('arrives with its proxy on the list, like any the person added', async () => {
    const connection = quietConnection();
    connection.scenarios.deliverAccount();
    const view = await vi.waitFor(async () => {
      const accounts = await connection.client.call('instance.list', null);
      const delivered = accounts.find((candidate) => candidate.instance.name === 'Acme Support');
      if (!delivered) throw new Error('not imported yet');
      return delivered;
    });
    expect(view.proxyHidden).toBeUndefined();
    expect(view.managed).toBeUndefined();
    const listed = await connection.client.call('proxy.list', null);
    expect(listed.find((proxy) => proxy.id === view.instance.proxyId)?.name).toBe(
      'Acme Tokyo Gateway',
    );

    const { unmount } = renderWithProviders(<AccountProxyLine view={view} />, { connection });
    expect(await screen.findByText('Acme Tokyo Gateway')).toBeInTheDocument();
    expect(screen.queryByText('公司代理伺服器')).toBeNull();
    unmount();
    // The person may switch it like any other.
    await expect(
      connection.client.call('instance.update', {
        id: view.instance.id,
        patch: { proxyId: ids.tokyo },
      }),
    ).resolves.toMatchObject({ instance: { proxyId: ids.tokyo } });
  });
});

describe('error text about an account', () => {
  it('changes only proxy problems of a hidden proxy', () => {
    const hidden = sampleInstance('work');
    const ordinary = sampleInstance('research');
    const timeout: ApiError = {
      code: 'proxy_timeout',
      message: 'late',
      params: { proxy: 'Tokyo 1' },
    };
    expect(describeAccountError(timeout, hidden, 'en')).toEqual({
      title: "The proxy server “Company proxy” didn't answer in time",
      hint: 'Your company manages this proxy. Contact your administrator.',
    });
    // An ordinary account, or another kind of error, reads as the catalog says.
    expect(describeAccountError(timeout, ordinary, 'zh-TW').title).toBe(
      '代理伺服器「Tokyo 1」沒有及時回應',
    );
    const disk: ApiError = { code: 'not_enough_disk', message: 'full' };
    expect(describeAccountError(disk, hidden, 'zh-TW').hint).not.toContain('公司');
  });

  it.each(['proxy_front_unreachable', 'proxy_exit_unreachable', 'proxy_exit_no_internet'] as const)(
    'tells of the company proxy by that name alone, whichever part of its way fails: %s',
    (code) => {
      const error: ApiError = { code, message: 'no answer', params: { proxy: 'managed-0a1b2c' } };
      const text = describeAccountError(error, sampleInstance('work'), 'zh-TW');
      expect(text.title).toContain('「公司代理伺服器」');
      expect(text.hint).toBe('這個代理由公司管理，請聯絡管理員。');
    },
  );

  it('sends the person to the administrator when nothing is stored for the company’s proxy', () => {
    const missing: ApiError = {
      code: 'keychain_failed',
      message: 'nothing is stored for the proxy on this computer',
      params: { reason: 'not_stored' },
    };
    expect(describeAccountError(missing, sampleInstance('work'), 'zh-TW')).toEqual({
      title: '「公司代理伺服器」這個代理要重新填一次',
      hint: '這個代理由公司管理，請聯絡管理員。',
    });
  });

  it('sends the person to the administrator, not to settings, for a proxy not set yet', () => {
    const notSet: ApiError = {
      code: 'proxy_not_set',
      message: 'the account has no proxy',
      params: { account: 'claude4' },
    };
    expect(describeAccountError(notSet, { proxyHidden: true }, 'en').hint).toBe(
      'Your company manages this account’s proxy. Contact your administrator to set one up.',
    );
    expect(describeAccountError(notSet, sampleInstance('research'), 'zh-TW').hint).toContain(
      '請在帳號設定中選擇代理伺服器',
    );
  });
});
