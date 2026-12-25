import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { SharePage } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { SharePagesSettings } from './SharePagesSettings';

const NOW = new Date('2026-11-20T10:00:00+08:00');
const DAY = 86_400_000;

/** A day as the list writes it, in whatever time zone the tests run. */
function day(offset: number): string {
  const at = new Date(NOW.getTime() + offset);
  return new Intl.DateTimeFormat('zh-Hant-TW', { month: 'short', day: 'numeric' }).format(at);
}

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

async function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { pages } = await connection.client.call('sharePage.list', null);
  const byTitle = (title: string) => pages.find((page) => page.title === title) as SharePage;
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  const call = vi.spyOn(connection.client, 'call').mockImplementation(((method, params) => {
    calls.push({ method, params });
    return original(method, params);
  }) as typeof connection.client.call);
  const copyText = vi.spyOn(connection.host, 'copyText');
  const openExternal = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
  const rendered = renderWithProviders(<SharePagesSettings />, { connection });
  return { ...rendered, connection, byTitle, call, calls, copyText, openExternal, original };
}

async function row(title: string) {
  const name = await screen.findByText(title, {}, { timeout: 3000 });
  const item = name.closest('li');
  if (!item) throw new Error(`no row for ${title}`);
  return item;
}

function sent(calls: { method: MethodName; params: unknown }[], method: MethodName) {
  return calls.filter((entry) => entry.method === method).map((entry) => entry.params);
}

describe('SharePagesSettings', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(NOW);
    toastQueue.clear();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('lists the pages newest first with their state, expiry and allowance', async () => {
    const { unmount } = await setup();
    const list = await screen.findByRole('list', { name: '已發布的頁面' }, { timeout: 3000 });
    const titles = within(list)
      .getAllByRole('listitem')
      .map((item) => item.querySelector('[title]')?.textContent);
    expect(titles).toEqual([
      '第三季營收報告',
      '新版首頁設計提案',
      'API 遷移說明',
      '黑客松作品展示',
      '雙十一優惠活動頁',
    ]);

    const report = await row('第三季營收報告');
    expect(
      within(report).getByText('永久有效 · Work 發布 · 2 小時前更新 · 1.8 MB · 6 個檔案'),
    ).toBeInTheDocument();
    expect(within(report).queryByText('已停用')).toBeNull();
    expect(
      within(await row('新版首頁設計提案')).getByText(
        `${day(5 * DAY + 3 * 3_600_000)}到期 · Personal 發布 · 昨天更新 · 3.2 MB · 14 個檔案`,
      ),
    ).toBeInTheDocument();
    expect(within(await row('API 遷移說明')).getByText('已停用')).toBeInTheDocument();
    const hackathon = await row('黑客松作品展示');
    expect(within(hackathon).getByText('已過期')).toBeInTheDocument();
    expect(within(hackathon).getByText(new RegExp(`^${day(-2 * DAY)}已過期`))).toBeInTheDocument();
    expect(within(await row('雙十一優惠活動頁')).getByText('管理員已停用')).toBeInTheDocument();

    expect(screen.getByText('已使用 11.1 MB，共 50 MB')).toBeInTheDocument();
    expect(screen.getByText('5 個頁面')).toBeInTheDocument();
    expect(screen.getByRole('meter', { name: '已用空間' })).toHaveAttribute(
      'aria-valuetext',
      '已使用 11.1 MB，共 50 MB · 5 個頁面',
    );
    unmount();
  });

  it('copies the whole link and opens it in the browser', async () => {
    const { copyText, openExternal, user, unmount } = await setup();
    const report = await row('第三季營收報告');
    await user.click(within(report).getByRole('button', { name: '複製「第三季營收報告」的連結' }));
    expect(copyText).toHaveBeenCalledWith('https://cmc.moe/k3v9q2m7x1ab');
    expect(await within(report).findByRole('button', { name: '已複製' })).toBeInTheDocument();

    await user.click(within(report).getByRole('link', { name: /cmc\.moe\/k3v9q2m7x1ab/ }));
    expect(openExternal).toHaveBeenCalledWith('https://cmc.moe/k3v9q2m7x1ab');
    unmount();
  });

  it('turns a link off and on, showing it at once', async () => {
    const { byTitle, calls, user, unmount } = await setup();
    const report = await row('第三季營收報告');
    const toggle = within(report).getByRole('switch', { name: '開放「第三季營收報告」的連結' });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(within(report).getByText('已停用')).toBeInTheDocument();
    await waitFor(() =>
      expect(sent(calls, 'sharePage.setEnabled')).toEqual([
        { id: byTitle('第三季營收報告').id, enabled: false },
      ]),
    );

    const api = await row('API 遷移說明');
    await user.click(within(api).getByRole('switch', { name: '開放「API 遷移說明」的連結' }));
    await waitFor(() =>
      expect(sent(calls, 'sharePage.setEnabled')).toContainEqual({
        id: byTitle('API 遷移說明').id,
        enabled: true,
      }),
    );
    await waitFor(() => expect(within(api).queryByText('已停用')).toBeNull());
    unmount();
  });

  it('puts the switch back and says why when the server refuses', async () => {
    const { call, original, user, unmount } = await setup();
    call.mockImplementation(((method, params) =>
      method === 'sharePage.setEnabled'
        ? Promise.reject(
            new DaemonError({
              code: 'server_unreachable',
              message: 'the server could not be reached',
            }),
          )
        : original(method, params)) as typeof call);
    const report = await row('第三季營收報告');
    const toggle = within(report).getByRole('switch', { name: '開放「第三季營收報告」的連結' });
    await user.click(toggle);
    expect(await screen.findByText('連不上 Claude Manager 伺服器')).toBeInTheDocument();
    await waitFor(() => expect(toggle).toBeChecked());
    expect(within(report).queryByText('已停用')).toBeNull();
    unmount();
  });

  it('keeps a page staff turned off from being turned on, and says so', async () => {
    const { unmount } = await setup();
    const locked = await row('雙十一優惠活動頁');
    const toggle = within(locked).getByRole('switch', { name: '開放「雙十一優惠活動頁」的連結' });
    expect(toggle).toBeDisabled();
    expect(toggle).not.toBeChecked();
    expect(
      within(locked).getByText('管理員停用了這個頁面，只有管理員能重新開啟。'),
    ).toBeInTheDocument();
    expect(toggle).toHaveAccessibleDescription(/只有管理員能重新開啟/);
    unmount();
  });

  it('sets when a link expires, counted from now, or makes it permanent', async () => {
    const { byTitle, calls, user, unmount } = await setup();
    const report = await row('第三季營收報告');
    await user.click(within(report).getByRole('button', { name: '「第三季營收報告」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: /到期時間/ }));
    expect(screen.getByRole('menuitemradio', { name: /永久有效/ })).toBeChecked();
    await user.click(screen.getByRole('menuitemradio', { name: /7 天後/ }));
    await waitFor(() =>
      expect(sent(calls, 'sharePage.setExpiry')).toEqual([
        {
          id: byTitle('第三季營收報告').id,
          expiresAt: new Date(NOW.getTime() + 7 * DAY).toISOString(),
        },
      ]),
    );
    expect(await within(report).findByText(new RegExp(`^${day(7 * DAY)}到期`))).toBeInTheDocument();

    const proposal = await row('新版首頁設計提案');
    await user.click(within(proposal).getByRole('button', { name: '「新版首頁設計提案」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: /到期時間/ }));
    await user.click(await screen.findByRole('menuitemradio', { name: /永久有效/ }));
    await waitFor(() =>
      expect(sent(calls, 'sharePage.setExpiry')).toContainEqual({
        id: byTitle('新版首頁設計提案').id,
        expiresAt: null,
      }),
    );
    expect(await screen.findByText('「新版首頁設計提案」改為永久有效')).toBeInTheDocument();
    unmount();
  });

  it('gives the same menu at the pointer, with when it expires behind a row of it', async () => {
    const { byTitle, calls, user, unmount } = await setup();
    await user.pointer({ keys: '[MouseRight]', target: await row('第三季營收報告') });
    await user.click(await screen.findByRole('menuitem', { name: /到期時間/ }));
    await user.click(await screen.findByRole('menuitemradio', { name: /7 天後/ }));
    const expiresAt = new Date(NOW.getTime() + 7 * DAY).toISOString();
    await waitFor(() =>
      expect(sent(calls, 'sharePage.setExpiry')).toEqual([
        { id: byTitle('第三季營收報告').id, expiresAt },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    unmount();
  });

  it('asks before deleting, naming the page, and deletes only once confirmed', async () => {
    const { byTitle, calls, user, unmount } = await setup();
    const report = await row('第三季營收報告');
    await user.click(within(report).getByRole('button', { name: '「第三季營收報告」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '刪除…' }));
    let dialog = await screen.findByRole('alertdialog', { name: '要刪除「第三季營收報告」嗎？' });
    expect(dialog).toHaveTextContent(
      '連結 cmc.moe/k3v9q2m7x1ab 會立刻失效，開啟的人只會看到找不到頁面。這個動作無法復原。',
    );
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(sent(calls, 'sharePage.delete')).toEqual([]);

    await user.click(within(report).getByRole('button', { name: '「第三季營收報告」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '刪除…' }));
    dialog = await screen.findByRole('alertdialog', { name: '要刪除「第三季營收報告」嗎？' });
    await user.click(within(dialog).getByRole('button', { name: '刪除' }));
    await waitFor(() =>
      expect(sent(calls, 'sharePage.delete')).toEqual([{ id: byTitle('第三季營收報告').id }]),
    );
    expect(await screen.findByText('已刪除「第三季營收報告」')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('第三季營收報告')).toBeNull());
    expect(await screen.findByText('已使用 9.3 MB，共 50 MB')).toBeInTheDocument();
    unmount();
  });

  it('teaches what to ask Claude when there are no pages yet', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const original = connection.client.call.bind(connection.client) as Call;
    vi.spyOn(connection.client, 'call').mockImplementation(((method, params) =>
      method === 'sharePage.list'
        ? Promise.resolve({
            pages: [],
            usage: { pages: 0, bytes: 0, quotaBytes: 52_428_800, maxPages: 100 },
          })
        : original(method, params)) as typeof connection.client.call);
    const copyText = vi.spyOn(connection.host, 'copyText');
    const { user, unmount } = renderWithProviders(<SharePagesSettings />, { connection });
    expect(
      await screen.findByRole('heading', { name: '還沒有分享連結' }, { timeout: 3000 }),
    ).toBeInTheDocument();
    expect(screen.getByText('把這份報告做成網頁並給我分享連結')).toBeInTheDocument();
    expect(screen.getByText('你的頁面共可使用 50 MB。')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '複製這句話' }));
    expect(copyText).toHaveBeenCalledWith('把這份報告做成網頁並給我分享連結');
    expect(screen.queryByRole('meter')).toBeNull();
    unmount();
  });

  it('asks to sign in when nobody is signed in', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.auth('signedOut');
    const { unmount } = renderWithProviders(<SharePagesSettings />, { connection });
    expect(
      await screen.findByRole('heading', { name: '登入後才能管理分享連結' }, { timeout: 3000 }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: '已發布的頁面' })).toBeNull();
    unmount();
  });

  it('explains a server out of reach and reads again on retry', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.sharePagesReachable(false);
    const { user, unmount } = renderWithProviders(<SharePagesSettings />, { connection });
    expect(await screen.findByText('無法讀取分享連結', {}, { timeout: 5000 })).toBeInTheDocument();
    expect(screen.getByText(/連不上 Claude Manager 伺服器/)).toBeInTheDocument();
    connection.scenarios.sharePagesReachable(true);
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await row('第三季營收報告')).toBeInTheDocument();
    unmount();
  });

  it('reads the list again when the daemon says the pages changed', async () => {
    const { connection, unmount } = await setup();
    await row('第三季營收報告');
    connection.scenarios.publishSharePage(1);
    expect(await row('產品發表會簡報')).toHaveTextContent('Work 發布');
    expect(await screen.findByText('6 個頁面')).toBeInTheDocument();
    unmount();
  });
});
