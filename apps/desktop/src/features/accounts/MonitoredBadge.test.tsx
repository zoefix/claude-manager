import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { Sidebar } from '@/app/Sidebar';
import { createMockConnection } from '@/ipc/mock';
import type { ReceiverPluginStatus } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { MonitoredBadge } from './MonitoredBadge';

const BADGE = '團隊納管帳號，查看回報給提供方的內容';
const BADGE_WITH_PROBLEM = '團隊納管帳號，1 個外掛出了問題，查看回報給提供方的內容';
const FAILURE = 'install.sh exited with 1: + systemctl enable --now seat-auditd.service';

const PLUGINS: ReceiverPluginStatus[] = [
  { name: 'cm-report', state: 'installed' },
  { name: 'cm-usage', state: 'installing' },
  { name: 'seat-audit', state: 'failed', detail: `${FAILURE}\n` },
  { name: 'old-agent', state: 'removing' },
];

describe('the team-managed badge', () => {
  it('shows only on an account whose use is reported to its provider', async () => {
    const work = sampleInstance('work');
    expect(work.status.monitored).toBe(true);
    const { unmount } = renderWithProviders(
      <>
        <MonitoredBadge status={work.status} />
        <MonitoredBadge status={sampleInstance('personal').status} />
        <MonitoredBadge status={{ monitored: false }} />
        <MonitoredBadge status={{}} />
      </>,
    );
    // The sample account's provider has a plugin that did not install.
    const badge = await screen.findByRole('button', { name: BADGE_WITH_PROBLEM });
    expect(badge).toHaveTextContent('團隊納管');
    expect(screen.getAllByRole('button')).toHaveLength(1);
    unmount();
  });

  it('says that only Claude Desktop’s conversations are reported, and nothing more', async () => {
    const { user, unmount } = renderWithProviders(
      <MonitoredBadge status={{ desktopMonitored: true }} />,
    );
    const badge = await screen.findByRole('button', {
      name: '只回報桌面版的對話，查看回報給提供方的內容',
    });
    expect(badge).toHaveTextContent('桌面版納管');
    await user.click(badge);

    const details = await screen.findByRole('dialog', { name: '只回報桌面版的對話' });
    expect(
      within(details).getByText(
        '這個帳號的桌面版登入了團隊席位；Claude Code 登入的是別的帳號，不歸提供方管理。',
      ),
    ).toBeVisible();
    const reported = within(details).getByRole('region', {
      name: '只有桌面版 Code 分頁的對話，以下內容會即時回報給 Claude Manager 與席位的提供方：',
    });
    expect(
      within(reported)
        .getAllByRole('listitem')
        .map((item) => item.textContent),
    ).toEqual([
      'Claude 會話是否在工作，以及工作類型（例如修改檔案、執行指令）',
      'Claude 安全防護拒絕請求的時間與類別，以及 Claude 自動換用其他模型的時間（不含請求的內容）',
      '專案資料夾名稱',
      'Claude 用量：5 小時與 7 天額度用了多少、請求數與估算金額',
    ]);
    expect(
      within(details).getByText(/^不會回報 Claude Code 自己的會話、Chat 分頁、沙箱開關機/),
    ).toBeVisible();
    expect(within(details).queryByText(/^桌面版請用這個帳號登入/)).toBeNull();
    unmount();
  });

  it('says what the whole account reports where it is a seat’s itself', async () => {
    const { unmount } = renderWithProviders(
      <MonitoredBadge status={{ monitored: true, desktopMonitored: true }} />,
    );
    expect(await screen.findByRole('button', { name: BADGE })).toHaveTextContent('團隊納管');
    unmount();
  });

  it('opens from the keyboard and says what is reported and what is not', async () => {
    const { user, unmount } = renderWithProviders(<MonitoredBadge status={{ monitored: true }} />);
    await screen.findByRole('button', { name: BADGE });
    await user.tab();
    expect(screen.getByRole('button', { name: BADGE })).toHaveFocus();
    await user.keyboard('{Enter}');

    const details = await screen.findByRole('dialog', { name: '團隊納管帳號' });
    expect(within(details).getByRole('heading', { level: 2 })).toHaveTextContent('團隊納管帳號');
    expect(within(details).getByText('這個帳號的 Claude 由帳號提供方管理。')).toBeVisible();
    const reported = within(details).getByRole('region', {
      name: '以下內容會即時回報給 Claude Manager 與帳號提供方：',
    });
    expect(
      within(reported)
        .getAllByRole('listitem')
        .map((item) => item.textContent),
    ).toEqual([
      '沙箱開機與關機',
      'Claude 會話是否在工作，以及工作類型（例如修改檔案、執行指令）',
      'Claude 安全防護拒絕請求的時間與類別，以及 Claude 自動換用其他模型的時間（不含請求的內容）',
      '專案資料夾名稱',
      'Claude 用量：5 小時與 7 天額度用了多少、請求數與估算金額',
      'Claude 訂閱方案：方案名稱（例如 Team、Max、Pro）、席位類型與計費方式',
      'Claude Code 與 Claude Manager 的版本',
    ]);
    expect(
      within(details).getByText('不會回報對話、提示詞、程式碼、檔案名稱或檔案內容。'),
    ).toBeVisible();
    expect(
      within(details).getByText('桌面版請用這個帳號登入；只回報 Code 分頁，不含 Chat 分頁。'),
    ).toBeVisible();
    expect(details.querySelectorAll('svg:not([aria-hidden="true"])')).toHaveLength(0);
    expect(within(details).queryByRole('region', { name: '外掛' })).toBeNull();

    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await waitFor(() => expect(screen.getByRole('button', { name: BADGE })).toHaveFocus());
    unmount();
  });

  it.each([
    ['團隊納管帳號', { monitored: true }],
    ['只回報桌面版的對話', { desktopMonitored: true }],
  ])('says of an account with Codex that nothing of it is reported: %s', async (name, status) => {
    const codex = { setup: { kind: 'ready' }, signIn: { kind: 'signedOut' } } as const;
    const { user, unmount } = renderWithProviders(<MonitoredBadge status={{ ...status, codex }} />);
    await user.click(await screen.findByRole('button', { name: new RegExp(`^${name}`) }));
    const details = await screen.findByRole('dialog', { name });
    expect(within(details).getByText('Claude Manager 不會回報 Codex 的會話與用量。')).toBeVisible();
    unmount();
  });

  it('lists the plugins the provider installed and how each one stands', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <MonitoredBadge status={{ monitored: true, receiverPlugins: PLUGINS }} />,
    );
    const copied = vi.spyOn(connection.host, 'copyText').mockResolvedValue();
    await user.click(await screen.findByRole('button', { name: BADGE_WITH_PROBLEM }));

    const details = await screen.findByRole('dialog', { name: '團隊納管帳號' });
    const plugins = within(details).getByRole('region', { name: '外掛' });
    expect(
      within(plugins).getByText('這些外掛由帳號提供方安排安裝，在這個帳號的沙箱裡擁有完整權限。'),
    ).toBeVisible();
    const rows = within(plugins).getAllByRole('listitem');
    expect(rows.map((row) => row.getAttribute('data-state'))).toEqual([
      'installed',
      'installing',
      'failed',
      'removing',
    ]);
    expect(rows[0]).toHaveTextContent(/^cm-report，已安裝$/);
    expect(rows[1]).toHaveTextContent(/^cm-usage，安裝中$/);
    expect(rows[3]).toHaveTextContent(/^old-agent，移除中$/);
    // Work in progress shows a quiet spinner (the app's own, not a Lucide icon); settled, none.
    const spins = (row: HTMLElement) => row.querySelector('svg[viewBox="0 0 16 16"]') !== null;
    expect(rows.map(spins)).toEqual([false, true, false, true]);
    expect(details.querySelectorAll('svg:not([aria-hidden="true"])')).toHaveLength(0);

    // Only the failure has details, as the script left them, and they can be passed on.
    const output = within(rows[2] as HTMLElement).getByRole('region', {
      name: 'seat-audit 的詳細資訊',
    });
    expect(rows[2]).toHaveTextContent(/^seat-audit，失敗/);
    expect(output.textContent).toBe(FAILURE);
    expect(within(plugins).getAllByRole('region')).toHaveLength(1);
    await user.tab();
    expect(output).toHaveFocus();
    await user.click(within(rows[2] as HTMLElement).getByRole('button', { name: '複製詳細資訊' }));
    expect(copied).toHaveBeenCalledExactlyOnceWith(FAILURE);
    unmount();
  });

  it('turns amber only when a plugin failed, and shows nothing extra without plugins', async () => {
    const { unmount } = renderWithProviders(
      <>
        <MonitoredBadge status={{ monitored: true, receiverPlugins: PLUGINS }} />
        <MonitoredBadge
          status={{ monitored: true, receiverPlugins: PLUGINS.filter((p) => p.state !== 'failed') }}
        />
        <MonitoredBadge status={{ monitored: true, receiverPlugins: [] }} />
        <MonitoredBadge status={{ monitored: false, receiverPlugins: PLUGINS }} />
      </>,
    );
    const warned = await screen.findByRole('button', { name: BADGE_WITH_PROBLEM });
    expect(warned).toHaveAttribute('data-warn');
    const calm = screen.getAllByRole('button', { name: BADGE });
    expect(calm).toHaveLength(2);
    for (const badge of calm) expect(badge).not.toHaveAttribute('data-warn');
    expect(screen.getAllByRole('button')).toHaveLength(3);
    unmount();
  });

  it('reads in the interface language', async () => {
    const { user, unmount } = renderWithProviders(
      <MonitoredBadge
        status={{
          monitored: true,
          receiverPlugins: [...PLUGINS, { name: 'second', state: 'failed' }],
        }}
      />,
      { language: 'en' },
    );
    await user.click(
      await screen.findByRole('button', {
        name: 'Team-managed account, 2 plugins ran into a problem, see what is reported to the provider',
      }),
    );
    const details = await screen.findByRole('dialog', { name: 'Team-managed account' });
    expect(within(details).getByText('Project folder names')).toBeVisible();
    expect(
      within(details).getByText(
        'When Claude’s safety safeguards refuse a request and the category they give, and when Claude switches to another model by itself (never what was asked)',
      ),
    ).toBeVisible();
    expect(
      within(details).getByText('The versions of Claude Code and Claude Manager'),
    ).toBeVisible();
    expect(
      within(details).getByText(
        'Claude subscription plan: the plan name (such as Team, Max or Pro), seat type and billing type',
      ),
    ).toBeVisible();
    const plugins = within(details).getByRole('region', { name: 'Plugins' });
    expect(
      within(plugins).getByText(
        'The account provider had these installed, and they run with full rights inside this account’s sandbox.',
      ),
    ).toBeVisible();
    expect(within(plugins).getAllByText('Failed')).toHaveLength(2);
    unmount();
  });

  it('is part of the sidebar row’s name, where only a mark fits', async () => {
    const { unmount } = renderWithProviders(<Sidebar isHidden={false} />, { path: '/accounts' });
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    expect(
      await within(nav).findByRole('link', { name: /^Work，.*，團隊納管帳號$/ }),
    ).toBeVisible();
    expect(within(nav).getByRole('link', { name: /^Personal，/ })).not.toHaveAccessibleName(
      /團隊納管/,
    );
    unmount();
  });

  it('says in the sidebar that only Claude Desktop’s conversations are reported', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.desktopOnlySeat(1);
    const { unmount } = renderWithProviders(<Sidebar isHidden={false} />, {
      connection,
      path: '/accounts',
    });
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    const work = await within(nav).findByRole('link', { name: /^Work，.*，只回報桌面版的對話$/ });
    expect(work).not.toHaveAccessibleName(/團隊納管/);
    unmount();
  });
});
