import { screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { MockRemoteScenario } from '@/ipc/mock/remote';
import type { RemoteLink, RemoteStatus, UpdatePairedPhone } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { PhoneRemoteSettings } from './PhoneRemoteSettings';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

interface Hold {
  method: MethodName;
  /** Only the calls this picks wait; all of the method's do without it. */
  when?: (params: unknown) => boolean;
  until: Promise<void>;
}

/** A promise a test settles when it lets a held call through. */
function held() {
  let release = () => {};
  const until = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { release, until };
}

/** `hold` keeps the calls it picks from reaching the mock until its promise settles. */
function setup(scenario: MockRemoteScenario = 'off', hold?: Hold) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote(scenario);
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    if (hold?.method === method && (hold.when?.(params) ?? true)) await hold.until;
    return original(method, params);
  }) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    calls.filter((entry) => entry.method === method).map((entry) => entry.params);
  return { ...renderWithProviders(<PhoneRemoteSettings />, { connection }), sent, connection };
}

/** The settings page on a mock whose scenarios the test drives. */
function renderedWith(scenario: MockRemoteScenario) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote(scenario);
  return { ...renderWithProviders(<PhoneRemoteSettings />, { connection }), connection };
}

/** Text split over a few elements, matched on the innermost element that holds all of it. */
function whole(text: string) {
  return (_content: string, element: Element | null) =>
    element?.textContent === text &&
    ![...element.children].some((child) => child.textContent === text);
}

async function row(name: string) {
  const list = await screen.findByRole('list', { name: '已加入的手機' });
  const item = within(list)
    .getAllByRole('listitem')
    .find((entry) => within(entry).queryByText(name));
  if (!item) throw new Error(`no row for ${name}`);
  return item;
}

describe('設定 › 手機', () => {
  beforeEach(() => toastQueue.clear());

  it('starts with the switch alone, and on without phones offers to add one', async () => {
    const { user, sent, unmount } = setup('off');
    const toggle = await screen.findByRole('switch', { name: '手機遙控' });
    expect(toggle).not.toBeChecked();
    expect(screen.queryByRole('list', { name: '已加入的手機' })).toBeNull();
    expect(toggle).toHaveAccessibleDescription(
      '用手機的 Agent Manager 看與操作這台電腦上的對話，全程端對端加密。',
    );
    expect(screen.queryByRole('button', { name: '加入手機' })).toBeNull();

    await user.click(toggle);
    expect(sent('remote.setEnabled')).toEqual([{ enabled: true }]);
    expect(await screen.findByRole('heading', { name: '還沒有手機' })).toBeInTheDocument();
    expect(screen.getByText('加入後，就能用手機看與操作這台電腦上的對話。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '加入手機' })).toBeEnabled();
    expect(toggle).toBeChecked();
    unmount();
  });

  it('lists the phones with platform, presence and use, under how the connection is', async () => {
    const { unmount } = setup('connected');
    expect(await screen.findByText('已連線 · 1 支手機在線')).toBeInTheDocument();
    const iphone = await row('Zoe 的 iPhone');
    expect(within(iphone).getByText('使用中')).toBeInTheDocument();
    expect(within(iphone).getByText(whole('iPhone · 可送訊息與回答 · 在線'))).toBeInTheDocument();
    const android = await row('工作用 Android');
    expect(within(android).queryByText('使用中')).toBeNull();
    expect(within(android).getByText('2 小時前')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '加入手機' })).toBeEnabled();
    expect(screen.getByRole('switch', { name: '手機遙控' })).toHaveAccessibleDescription(
      '已連線 · 1 支手機在線',
    );
    unmount();
  });

  it.each([
    ['keychainFailed', '無法讀取鑰匙圈', '重試'],
    ['replaced', '這台電腦在別處連上了，已暫停', '重新連線'],
  ] as const)('explains a %s connection and offers its fix', async (scenario, text, fix) => {
    const { unmount } = setup(scenario);
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: fix })).toBeEnabled();
    unmount();
  });

  it('counts down to the next try and tries again at once when asked', async () => {
    const { user, sent, unmount } = setup('retrying');
    expect(await screen.findByText(/^連不上伺服器，\d+ 秒後重試$/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '立即重試' }));
    expect(sent('remote.reconnect')).toHaveLength(1);
    expect(await screen.findByText('已連線 · 1 支手機在線')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '立即重試' })).toBeNull();
    unmount();
  });

  it('gets a failed keychain going again with 重試', async () => {
    const { user, unmount } = setup('keychainFailed');
    await user.click(await screen.findByRole('button', { name: '重試' }));
    expect(await screen.findByText('已連線 · 1 支手機在線')).toBeInTheDocument();
    unmount();
  });

  it('says how many phones fit when the daemon refuses one more, and marks a signed-out one', async () => {
    const { user, sent, unmount } = setup('limitReached');
    const old = await row('舊的 iPhone');
    expect(within(old).getByText('已登出會員')).toBeInTheDocument();
    const tester = await row('測試機');
    expect(
      within(tester).getByText(whole('Android · 完整訪問權限與終端機、可啟停帳號 · 在線')),
    ).toBeInTheDocument();
    const tablet = await row('家裡的平板');
    expect(within(tablet).getByText('只能看')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '加入手機' }));
    const sheet = await screen.findByRole('dialog', { name: '加入手機' });
    expect(
      await within(sheet).findByRole('heading', { name: '最多 5 支手機' }),
    ).toBeInTheDocument();
    expect(within(sheet).getByText('先移除一支手機，再加入新的。')).toBeInTheDocument();
    expect(within(sheet).queryByRole('button', { name: '重新產生' })).toBeNull();
    await waitFor(() => expect(within(sheet).getByRole('button', { name: '完成' })).toHaveFocus());
    expect(sent('remote.pairBegin')).toHaveLength(1);
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    unmount();
  });

  it('points out a new phone on the member, and signs it out after saying what that does', async () => {
    const { user, sent, unmount } = setup('newPhone');
    const notices = await screen.findByRole('region', { name: '提醒' });
    expect(within(notices).getByText('有新的手機登入了你的會員帳戶')).toBeInTheDocument();
    expect(within(notices).getByText('「Galaxy S25」 · 3 分鐘前')).toBeInTheDocument();
    await user.click(within(notices).getByRole('button', { name: '移除並讓它登出…' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '要讓「Galaxy S25」登出你的會員帳戶嗎？',
    });
    expect(
      within(dialog).getByText('它在所有電腦的會員登入都會撤銷，要再掃描 QR 碼才能使用。'),
    ).toBeInTheDocument();
    expect(within(dialog).queryByText('它也會從這台電腦移除。')).toBeNull();
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: '移除並讓它登出' }));
    expect(await screen.findByText('已讓它登出你的會員帳戶')).toBeInTheDocument();
    expect(sent('remote.phoneSignOut')).toEqual([{ device: expect.any(String) }]);
    await waitFor(() => expect(screen.queryByRole('region', { name: '提醒' })).toBeNull());
    unmount();
  });

  it('closes a notice and leaves the phone be', async () => {
    const { user, sent, unmount } = setup('newPhone');
    const notices = await screen.findByRole('region', { name: '提醒' });
    await user.click(within(notices).getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByRole('region', { name: '提醒' })).toBeNull());
    expect(sent('remote.noticeDismiss')).toEqual([{ device: expect.any(String) }]);
    expect(sent('remote.phoneSignOut')).toEqual([]);
    unmount();
  });

  it('tries again to sign out a lost phone the server did not', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.phoneRemote('connected');
    connection.scenarios.failPhoneSignOuts(true);
    const { user, unmount } = renderWithProviders(<PhoneRemoteSettings />, { connection });
    const android = await row('工作用 Android');
    await user.click(within(android).getByRole('button', { name: '「工作用 Android」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除…' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(within(dialog).getByRole('checkbox', { name: /手機遺失：同時讓它登出/ })).toBeChecked();
    await user.click(within(dialog).getByRole('button', { name: '移除' }));
    expect(await screen.findByText('已移除「工作用 Android」，但沒能讓它登出')).toBeInTheDocument();

    const notices = await screen.findByRole('region', { name: '提醒' });
    expect(
      within(notices).getByText('「工作用 Android」已從這台電腦移除，但還沒讓它登出'),
    ).toBeInTheDocument();
    await user.click(within(notices).getByRole('button', { name: '讓它登出' }));
    expect(await screen.findByText('沒能讓它登出，請再試一次')).toBeInTheDocument();
    expect(within(notices).getByRole('button', { name: '讓它登出' })).toBeEnabled();
    connection.scenarios.failPhoneSignOuts(false);
    await user.click(within(notices).getByRole('button', { name: '讓它登出' }));
    expect(await screen.findByText('已讓它登出你的會員帳戶')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole('region', { name: '提醒' })).toBeNull());
    unmount();
  });

  it('renames a phone in its sheet, here only', async () => {
    const { user, sent, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    expect(within(sheet).getByText(whole('iPhone · App 1.0.3 · 在線'))).toBeInTheDocument();
    await user.click(within(sheet).getByRole('button', { name: '重新命名' }));
    const field = within(sheet).getByRole('textbox', { name: '名稱' });
    await user.clear(field);
    await user.keyboard('{Enter}');
    expect(within(sheet).getByText('請輸入名稱')).toBeInTheDocument();
    await user.type(field, '  隨身的 iPhone {Enter}');
    await waitFor(() =>
      expect(sent('remote.phoneSet')).toEqual([
        { phone: expect.any(String), name: '隨身的 iPhone' },
      ]),
    );
    expect(await within(sheet).findByRole('button', { name: '重新命名' })).toHaveFocus();
    expect(await screen.findByRole('dialog', { name: '隨身的 iPhone' })).toBeInTheDocument();
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    expect(await screen.findByRole('button', { name: '隨身的 iPhone' })).toBeInTheDocument();
    unmount();
  });

  it('asks before giving a phone full access, and keeps it off when not confirmed', async () => {
    const { user, sent, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });
    expect(fullAccess).not.toBeChecked();
    expect(fullAccess).toHaveAccessibleDescription(
      '可以讓指令不經確認就執行：切到「自動」或「完整訪問權限」，或在核准時選「之後都允許」。也能改變對話：送斜線指令、切換推理強度、快速模式與輸出風格、倒回與分岔、開始子對話、開新的 worktree 或移除 worktree。也能指揮協作：對駕駛員與成員說話、派工、合併、核准成員的指令、修改專案與成員、清理舊版 worktree。也能刪除對話（刪了不能復原）。',
    );
    await user.click(fullAccess);
    let confirm = await screen.findByRole('alertdialog', {
      name: '要讓「Zoe 的 iPhone」使用完整訪問權限嗎？',
    });
    expect(
      within(confirm).getByText(
        /；之後修改檔案、執行指令都不再確認。它也能送斜線指令、.*倒回或分岔對話.*worktree。它也能指揮協作：.*核准成員要執行的指令.*，駕駛員與成員會照做。它也能刪除對話（刪了不能復原）。$/,
      ),
    ).toBeInTheDocument();
    expect(within(confirm).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(confirm).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(fullAccess).not.toBeChecked();

    await user.click(fullAccess);
    confirm = await screen.findByRole('alertdialog');
    await user.click(within(confirm).getByRole('button', { name: '開啟完整訪問權限' }));
    await waitFor(() => expect(fullAccess).toBeChecked());
    expect(sent('remote.phoneSet')).toEqual([
      { phone: expect.any(String), canUseFullAccess: true },
    ]);
    unmount();
  });

  it('gives full access only once the system verified the person, keeping it off otherwise', async () => {
    const { user, connection, unmount } = renderedWith('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });

    connection.scenarios.presenceAnswers('cancelled');
    await user.click(fullAccess);
    const confirm = await screen.findByRole('alertdialog');
    const give = within(confirm).getByRole('button', { name: '開啟完整訪問權限' });
    await user.click(give);
    expect(await within(confirm).findByText('已取消驗證，沒有做任何更改')).toBeInTheDocument();
    expect(within(confirm).getByText('要開啟，再按一次「開啟完整訪問權限」。')).toBeInTheDocument();
    expect(fullAccess).not.toBeChecked();

    connection.scenarios.presenceAnswers('verified');
    await user.click(give);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    await waitFor(() => expect(fullAccess).toBeChecked());
    expect(screen.queryByText('已讓「Zoe 的 iPhone」使用完整訪問權限')).toBeNull();
    unmount();
  });

  it('says so when full access was given without the system verifying the person', async () => {
    const { user, connection, unmount } = renderedWith('connected');
    connection.scenarios.presenceAnswers('unavailable');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });
    await user.click(fullAccess);
    const confirm = await screen.findByRole('alertdialog');
    await user.click(within(confirm).getByRole('button', { name: '開啟完整訪問權限' }));
    expect(await screen.findByText('已讓「Zoe 的 iPhone」使用完整訪問權限')).toBeInTheDocument();
    expect(
      screen.getByText('這台 Mac 沒有設定登入密碼，所以只用了 App 內的確認。'),
    ).toBeInTheDocument();
    await waitFor(() => expect(fullAccess).toBeChecked());
    unmount();
  });

  it('shows what a phone did lately, a few first', async () => {
    const { user, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const activity = await within(sheet).findByRole('region', { name: '最近的操作' });
    expect(await within(activity).findByText('回答核准或提問')).toBeInTheDocument();
    expect(within(activity).getByText('接續已結束的對話')).toBeInTheDocument();
    expect(within(activity).getByText('回答成員的問題')).toBeInTheDocument();
    expect(within(activity).getByText('已拒絕')).toBeInTheDocument();
    expect(within(activity).getAllByText(/^Work · /)).not.toHaveLength(0);
    expect(within(activity).queryByText('配對')).toBeNull();
    await user.click(within(activity).getByRole('button', { name: '顯示全部（21）' }));
    expect(within(activity).getByText('配對')).toBeInTheDocument();
    expect(within(activity).getByText('停止帳號')).toBeInTheDocument();
    expect(within(activity).getByText('失敗')).toBeInTheDocument();
    unmount();
  });

  it('removes a phone after saying what that does, signing it out when it was lost', async () => {
    const { user, sent, unmount } = setup('connected');
    const android = await row('工作用 Android');
    await user.click(within(android).getByRole('button', { name: '「工作用 Android」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除…' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '從這台電腦移除「工作用 Android」？',
    });
    expect(within(dialog).getByText('它會立刻斷線，要重新加入才能再使用。')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    // Signing out too is checked to begin with.
    expect(within(dialog).getByRole('checkbox', { name: /手機遺失：同時讓它登出/ })).toBeChecked();
    await user.click(within(dialog).getByRole('button', { name: '移除' }));
    expect(await screen.findByText('已移除「工作用 Android」並讓它登出')).toBeInTheDocument();
    expect(sent('remote.phoneRemove')).toEqual([{ phone: expect.any(String), signOut: true }]);
    await waitFor(() => expect(screen.queryByText('工作用 Android')).toBeNull());
    unmount();
  });

  it('removes a phone from its own sheet and closes it, only here when asked', async () => {
    const { user, sent, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    await user.click(within(sheet).getByRole('button', { name: '移除…' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('checkbox', { name: /手機遺失：同時讓它登出/ }));
    await user.click(within(dialog).getByRole('button', { name: '移除' }));
    expect(await screen.findByText('已移除「Zoe 的 iPhone」')).toBeInTheDocument();
    expect(sent('remote.phoneRemove')).toEqual([{ phone: expect.any(String), signOut: false }]);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    unmount();
  });

  it('turns phone remote on only once the system verified the person', async () => {
    const { release, until } = held();
    const { user, sent, unmount } = setup('off', { method: 'remote.setEnabled', until });
    const toggle = await screen.findByRole('switch', { name: '手機遙控' });
    await user.click(toggle);
    expect(await screen.findByText('等待系統驗證…')).toBeInTheDocument();
    expect(
      screen.getByText('請在系統視窗用 Touch ID 或這台 Mac 的登入密碼確認是你本人。'),
    ).toBeInTheDocument();
    expect(toggle).not.toBeChecked();
    expect(toggle).toHaveAttribute('aria-readonly', 'true');
    // Pressing again while the system's dialog is up asks nothing more.
    await user.click(toggle);
    expect(sent('remote.setEnabled')).toEqual([{ enabled: true }]);
    expect(toggle).not.toBeChecked();

    release();
    await waitFor(() => expect(toggle).toBeChecked());
    expect(screen.queryByText('等待系統驗證…')).toBeNull();
    expect(await screen.findByRole('heading', { name: '還沒有手機' })).toBeInTheDocument();
    unmount();
  });

  it('keeps phone remote off when the verification lets nothing through, and turns it off at once', async () => {
    const { user, sent, connection, unmount } = setup('off');
    connection.scenarios.presenceAnswers('cancelled');
    const toggle = await screen.findByRole('switch', { name: '手機遙控' });
    await user.click(toggle);
    expect(await screen.findByText('已取消驗證，沒有做任何更改')).toBeInTheDocument();
    expect(screen.getByText('要打開手機遙控，再按一次開關。')).toBeInTheDocument();
    expect(toggle).not.toBeChecked();
    expect(toggle).toHaveAccessibleDescription(
      '用手機的 Agent Manager 看與操作這台電腦上的對話，全程端對端加密。 已取消驗證，沒有做任何更改 要打開手機遙控，再按一次開關。',
    );
    expect(screen.queryByRole('button', { name: '加入手機' })).toBeNull();
    // Not a failure to report as a notification: the note says it all.
    expect(toastQueue.visibleToasts).toHaveLength(0);

    connection.scenarios.presenceAnswers('verified');
    await user.click(toggle);
    await waitFor(() => expect(toggle).toBeChecked());
    expect(screen.queryByText('已取消驗證，沒有做任何更改')).toBeNull();

    connection.scenarios.presenceAnswers('cancelled');
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(sent('remote.setEnabled')).toEqual([
      { enabled: true },
      { enabled: true },
      { enabled: false },
    ]);
    expect(screen.queryByText('已取消驗證，沒有做任何更改')).toBeNull();
    unmount();
  });

  it('says the server paused phone remote, counting down, and retries at once when asked', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.phoneRemote('connected');
    const original = connection.client.call.bind(connection.client) as Call;
    const calls: MethodName[] = [];
    vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
      calls.push(method);
      const result = await original(method, params);
      if (method !== 'remote.status') return result;
      const link: RemoteLink = {
        state: 'retrying',
        since: new Date().toISOString(),
        retryAt: new Date(Date.now() + 3_600_000).toISOString(),
        reason: 'phoneRemoteOff',
      };
      return { ...(result as RemoteStatus), link };
    }) as typeof connection.client.call);
    const { user, unmount } = renderWithProviders(<PhoneRemoteSettings />, { connection });
    expect(await screen.findByText('手機遙控暫停中，60 分鐘後重試')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: '手機遙控' })).toHaveAccessibleDescription(
      '手機遙控暫停中，60 分鐘後重試',
    );
    await user.click(screen.getByRole('button', { name: '立即重試' }));
    expect(calls.filter((method) => method === 'remote.reconnect')).toHaveLength(1);
    unmount();
  });

  it('lists 送出訊息 first, and marks a phone that may only look', async () => {
    const { user, sent, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    expect(within(sheet).getAllByRole('switch')).toEqual(
      ['送出訊息', '回答核准與提問', '使用完整訪問權限', '使用終端機', '啟動與停止帳號'].map(
        (name) => within(sheet).getByRole('switch', { name }),
      ),
    );
    const send = within(sheet).getByRole('switch', { name: '送出訊息' });
    expect(send).toBeChecked();
    expect(send).toHaveAccessibleDescription(
      '可以送訊息、停止回覆、換模型，也可以開始新的對話。也能整理對話列表：重新命名、置頂、排序專案。',
    );
    // Off is at once and asks nothing.
    await user.click(send);
    expect(send).not.toBeChecked();
    await waitFor(() =>
      expect(sent('remote.phoneSet')).toEqual([{ phone: expect.any(String), canSend: false }]),
    );
    expect(within(sheet).queryByText('等待系統驗證…')).toBeNull();
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const iphone = await row('Zoe 的 iPhone');
    expect(within(iphone).getByText(whole('iPhone · 只能看 · 在線'))).toBeInTheDocument();
    const android = await row('工作用 Android');
    expect(
      within(android).getByText(whole('Android · 可送訊息與回答 · 2 小時前')),
    ).toBeInTheDocument();
    unmount();
  });

  it('turns off what builds on a switch with it, says so, and keeps those unavailable until it is on', async () => {
    const { user, sent, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const send = within(sheet).getByRole('switch', { name: '送出訊息' });
    const answers = within(sheet).getByRole('switch', { name: '回答核准與提問' });
    const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });
    expect(answers).toHaveAccessibleDescription(
      '可以替你核准或拒絕請求、回答提問與計畫，也可以切到「自動接受編輯」。',
    );
    await user.click(fullAccess);
    const confirm = await screen.findByRole('alertdialog');
    await user.click(within(confirm).getByRole('button', { name: '開啟完整訪問權限' }));
    await waitFor(() => expect(fullAccess).toBeChecked());

    await user.click(send);
    await waitFor(() => expect(send).not.toBeChecked());
    expect(answers).not.toBeChecked();
    expect(fullAccess).not.toBeChecked();
    expect(
      await screen.findByText('也關掉了「回答核准與提問」與「使用完整訪問權限」'),
    ).toBeInTheDocument();
    expect(screen.getByText('「Zoe 的 iPhone」現在只能看。')).toBeInTheDocument();
    expect(answers).toBeDisabled();
    expect(answers).toHaveAccessibleDescription(/要先打開「送出訊息」。$/);
    expect(fullAccess).toBeDisabled();
    expect(fullAccess).toHaveAccessibleDescription(/要先打開「送出訊息」與「回答核准與提問」。$/);
    expect(sent('remote.phoneSet')).toEqual([
      { phone: expect.any(String), canUseFullAccess: true },
      { phone: expect.any(String), canSend: false },
    ]);

    await user.click(send);
    await waitFor(() => expect(send).toBeChecked());
    expect(answers).toBeEnabled();
    expect(answers).not.toBeChecked();
    expect(fullAccess).toBeDisabled();
    expect(fullAccess).toHaveAccessibleDescription(/要先打開「回答核准與提問」。$/);

    toastQueue.clear();
    await user.click(answers);
    await waitFor(() => expect(answers).toBeChecked());
    expect(fullAccess).toBeEnabled();
    await user.click(answers);
    await waitFor(() => expect(answers).not.toBeChecked());
    // Nothing built on it was on: nothing else to say.
    expect(toastQueue.visibleToasts).toHaveLength(0);
    unmount();
  });

  it('starts and stops accounts only once turned on, over 送出訊息, and says so in the list', async () => {
    const { user, sent, unmount } = setup('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const send = within(sheet).getByRole('switch', { name: '送出訊息' });
    const startStop = within(sheet).getByRole('switch', { name: '啟動與停止帳號' });
    expect(startStop).not.toBeChecked();
    expect(startStop).toHaveAccessibleDescription(
      '可以啟動停著的帳號，或停止執行中的帳號。停止會中斷那個帳號裡進行中的對話，手機會先說有幾段並請你確認。',
    );
    await user.click(startStop);
    await waitFor(() => expect(startStop).toBeChecked());
    expect(sent('remote.phoneSet')).toEqual([{ phone: expect.any(String), canStartStop: true }]);

    await user.click(send);
    await waitFor(() => expect(send).not.toBeChecked());
    expect(startStop).not.toBeChecked();
    expect(
      await screen.findByText('也關掉了「回答核准與提問」與「啟動與停止帳號」'),
    ).toBeInTheDocument();
    expect(startStop).toBeDisabled();
    expect(startStop).toHaveAccessibleDescription(/要先打開「送出訊息」。$/);

    await user.click(send);
    await waitFor(() => expect(send).toBeChecked());
    expect(startStop).toBeEnabled();
    await user.click(startStop);
    await waitFor(() => expect(startStop).toBeChecked());
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const iphone = await row('Zoe 的 iPhone');
    expect(
      within(iphone).getByText(whole('iPhone · 可送訊息、可啟停帳號 · 在線')),
    ).toBeInTheDocument();
    unmount();
  });

  it('turns off full access and the terminal with 回答核准與提問 and says why', async () => {
    const { user, unmount } = setup('limitReached');
    await user.click(await screen.findByRole('button', { name: '測試機' }));
    const sheet = await screen.findByRole('dialog');
    const answers = within(sheet).getByRole('switch', { name: '回答核准與提問' });
    const fullAccess = within(sheet).getByRole('switch', { name: '使用完整訪問權限' });
    expect(fullAccess).toBeChecked();
    await user.click(answers);
    await waitFor(() => expect(fullAccess).not.toBeChecked());
    expect(
      await screen.findByText('也關掉了「使用完整訪問權限」與「使用終端機」'),
    ).toBeInTheDocument();
    expect(screen.getByText('完整訪問權限要先開著「回答核准與提問」。')).toBeInTheDocument();
    expect(within(sheet).getByRole('switch', { name: '使用終端機' })).not.toBeChecked();
    unmount();
  });

  it('turns 送出訊息 back on only once the system verified the person, keeping it off otherwise', async () => {
    const { user, connection, unmount } = renderedWith('connected');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const send = within(sheet).getByRole('switch', { name: '送出訊息' });
    await user.click(send);
    await waitFor(() => expect(send).not.toBeChecked());

    connection.scenarios.presenceAnswers('cancelled');
    await user.click(send);
    expect(await within(sheet).findByText('已取消驗證，沒有做任何更改')).toBeInTheDocument();
    expect(within(sheet).getByText('要開啟，再按一次開關。')).toBeInTheDocument();
    expect(send).not.toBeChecked();
    // Only the row that asked says so.
    expect(within(sheet).getAllByText('已取消驗證，沒有做任何更改')).toHaveLength(1);

    connection.scenarios.presenceAnswers('failed');
    await user.click(send);
    expect(await within(sheet).findByText('無法確認是你本人，沒有做任何更改')).toBeInTheDocument();
    expect(send).not.toBeChecked();

    connection.scenarios.presenceAnswers('verified');
    await user.click(send);
    await waitFor(() => expect(send).toBeChecked());
    expect(within(sheet).queryByText('無法確認是你本人，沒有做任何更改')).toBeNull();
    const status = await connection.client.call('remote.status', null);
    expect(status.phones[0]?.canSend).toBe(true);
    unmount();
  });

  it('shows a switch busy while the system verifies, and takes no second press', async () => {
    const { release, until } = held();
    const { user, sent, unmount } = setup('connected', {
      method: 'remote.phoneSet',
      when: (params) => (params as UpdatePairedPhone).canAnswer === true,
      until,
    });
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const answers = within(sheet).getByRole('switch', { name: '回答核准與提問' });
    await user.click(answers);
    await waitFor(() => expect(answers).not.toBeChecked());

    await user.click(answers);
    expect(await within(sheet).findByText('等待系統驗證…')).toBeInTheDocument();
    expect(answers).not.toBeChecked();
    expect(answers).toHaveAttribute('aria-readonly', 'true');
    await user.click(answers);
    expect(sent('remote.phoneSet')).toEqual([
      { phone: expect.any(String), canAnswer: false },
      { phone: expect.any(String), canAnswer: true },
    ]);

    release();
    await waitFor(() => expect(answers).toBeChecked());
    expect(within(sheet).queryByText('等待系統驗證…')).toBeNull();
    expect(answers).not.toHaveAttribute('aria-readonly');
    unmount();
  });

  it('says so when a switch was turned on without the system verifying the person', async () => {
    const { user, connection, unmount } = renderedWith('connected');
    connection.scenarios.presenceAnswers('unavailable');
    await user.click(await screen.findByRole('button', { name: 'Zoe 的 iPhone' }));
    const sheet = await screen.findByRole('dialog');
    const send = within(sheet).getByRole('switch', { name: '送出訊息' });
    await user.click(send);
    await waitFor(() => expect(send).not.toBeChecked());
    await user.click(send);
    expect(await screen.findByText('已讓「Zoe 的 iPhone」送出訊息')).toBeInTheDocument();
    expect(
      screen.getByText('這台 Mac 沒有設定登入密碼，所以只用了 App 內的確認。'),
    ).toBeInTheDocument();
    await waitFor(() => expect(send).toBeChecked());
    unmount();
  });

  it('opens the sheet on a phone that asks to pair while none is open', async () => {
    const { unmount } = setup('pairingRequested');
    const sheet = await screen.findByRole('dialog', { name: '加入手機' });
    expect(within(sheet).getByText('「Zoe 的 Pixel」要求配對')).toBeInTheDocument();
    await waitFor(() => expect(within(sheet).getByRole('button', { name: '拒絕' })).toHaveFocus());
    unmount();
  });
});
