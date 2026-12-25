import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { nextVersion } from '@/ipc/mock/updates';
import { idleAccount, movingAccount, sampleDiskLocations, stubDisks } from '@/test/disks';
import { renderWithProviders } from '@/test/renderWithProviders';
import { readChatsInProgress } from './chatsInProgress';
import { UpdateBanner } from './UpdateBanner';
import { UpdateSettingsRow } from './UpdateSettingsRow';
import { asking, END, forgetChats, openChat, START, tell } from './updateTestKit';
import { currentUpdateWait, waitForTurns } from './updateWaitStore';

afterEach(() => forgetChats());

const NEXT = nextVersion(__APP_VERSION__);

/** A downloaded update; Work and Personal run, and Client A starts. */
async function readyConnection() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('update.status', null);
  connection.scenarios.appUpdate('ready');
  return connection;
}

function Window() {
  const dialogs = useDialogs();
  return (
    <>
      <UpdateBanner />
      <button type="button" onClick={() => dialogs.open({ kind: 'update' })}>
        open
      </button>
    </>
  );
}

/** The question 「安裝並重新開啟」 asks from the update sheet. */
async function confirmFromSheet(connection: Awaited<ReturnType<typeof readyConnection>>) {
  const rendered = renderWithProviders(<Window />, { connection });
  await rendered.user.click(await screen.findByRole('button', { name: 'open' }));
  const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });
  const install = within(sheet).getByRole('button', { name: '安裝並重新開啟' });
  await waitFor(() => expect(install).toBeEnabled());
  await rendered.user.click(install);
  const confirm = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });
  return { ...rendered, sheet, confirm };
}

const buttonsOf = (dialog: HTMLElement) =>
  within(dialog)
    .getAllByRole('button')
    .map((button) => button.textContent);

describe('installing with conversations in progress', () => {
  it('keeps the plain question when no conversation is in the middle of anything', async () => {
    const connection = await readyConnection();
    openChat(1, '已經做完', START, END);
    const { confirm, unmount } = await confirmFromSheet(connection);
    expect(confirm).toHaveTextContent('3 個執行中的帳號會停止，開著的對話與 Shell 也會結束。');
    expect(within(confirm).queryByRole('list')).toBeNull();
    expect(buttonsOf(confirm)).toEqual(['取消', '安裝並重新開啟']);
    unmount();
  });

  it('lists one at work and waits for its turn by default, closing the sheet', async () => {
    const connection = await readyConnection();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    openChat(1, '修正登入流程', START);
    const { confirm, user, unmount } = await confirmFromSheet(connection);

    expect(confirm).toHaveTextContent('更新會中斷這段對話。更新後分頁會放回原位，按「繼續」接回。');
    const list = within(confirm).getByRole('list', { name: '進行中的對話' });
    const [row] = within(list).getAllByRole('listitem');
    expect(row).toHaveTextContent('修正登入流程');
    expect(row).toHaveTextContent('Work');
    expect(row).toHaveTextContent('Claude 工作中');
    expect(confirm).toHaveTextContent('3 個執行中的帳號會停止，Shell 也會結束。');
    expect(confirm).not.toHaveTextContent('在等你回答');
    expect(buttonsOf(confirm)).toEqual(['稍後', '現在更新', '這一輪結束後再更新']);
    const wait = within(confirm).getByRole('button', { name: '這一輪結束後再更新' });
    expect(wait).toHaveFocus();
    expect(within(confirm).getByRole('button', { name: '現在更新' })).toHaveAttribute(
      'data-tone',
      'danger',
    );

    await user.click(wait);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(await screen.findByText(`這一輪結束後更新到 ${NEXT}`)).toBeInTheDocument();
    expect(screen.getByText('還在等 1 段對話')).toBeInTheDocument();
    expect(currentUpdateWait()).toMatchObject({ kind: 'waiting', version: NEXT });
    expect(installUpdate).not.toHaveBeenCalled();
    unmount();
  });

  it('folds many into 「還有 N 段」 and says the questions do not wait', async () => {
    const connection = await readyConnection();
    openChat(1, '第一段', START);
    openChat(1, '第二段', START);
    openChat(2, '第三段', START);
    openChat(2, '第四段', START);
    openChat(1, '第五段', START, asking('p1'));
    openChat(2, '第六段', START, asking('p2'));
    const { confirm, user, unmount } = await confirmFromSheet(connection);

    expect(confirm).toHaveTextContent('更新會中斷這 6 段對話');
    const list = within(confirm).getByRole('list', { name: '進行中的對話' });
    expect(
      within(list)
        .getAllByRole('listitem')
        .map((row) => row.textContent),
    ).toEqual([
      expect.stringContaining('第一段'),
      expect.stringContaining('第二段'),
      expect.stringContaining('第三段'),
    ]);
    const more = within(confirm).getByRole('button', { name: '還有 3 段' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    await user.click(more);
    const rows = within(list).getAllByRole('listitem');
    expect(rows).toHaveLength(6);
    expect(rows[2]).toHaveTextContent('Personal');
    expect(rows[5]).toHaveTextContent('第六段');
    expect(rows[5]).toHaveTextContent('在等你回答');
    expect(within(confirm).getByRole('button', { name: '收合' })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
    expect(confirm).toHaveTextContent(
      '「這一輪結束後再更新」只等 Claude 工作中的對話；在等你回答的對話會保留到更新後再繼續，但還沒回答的問題會消失。',
    );
    unmount();
  });

  it.each([
    ['Codex', ['codex', 'codex'], '只等 Codex 工作中的對話；'],
    ['either', [undefined, 'codex'], '只等工作中的對話；'],
  ] as const)('says whose each is where the account has both: %s', async (_, whose, waits) => {
    const connection = await readyConnection();
    connection.scenarios.codex.play(2, 'signedIn');
    const first = openChat(2, '第一段', START);
    const second = openChat(2, '第二段', START, asking('p1'));
    const terminal = useTerminalStore.getState();
    terminal.updateTab(first, { provider: whose[0] });
    terminal.updateTab(second, { provider: whose[1] });
    const { confirm, unmount } = await confirmFromSheet(connection);
    const rows = within(within(confirm).getByRole('list', { name: '進行中的對話' })).getAllByRole(
      'listitem',
    );
    const name = whose[0] ? 'Codex' : 'Claude';
    expect(rows[0]).toHaveTextContent(`第一段${name}Personal·${name} 工作中`);
    expect(rows[1]).toHaveTextContent('第二段CodexPersonal·在等你回答');
    expect(confirm).toHaveTextContent(`「這一輪結束後再更新」${waits}`);
    unmount();
  });

  it('offers no waiting when they only wait for answers, and updates now', async () => {
    const connection = await readyConnection();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    openChat(1, '要刪掉舊分支嗎', START, asking('p1'));
    const { confirm, user, unmount } = await confirmFromSheet(connection);

    expect(within(confirm).getByRole('listitem')).toHaveTextContent('在等你回答');
    expect(confirm).toHaveTextContent('更新會中斷這段對話。');
    expect(confirm).toHaveTextContent('還沒回答的問題在更新後會消失。');
    expect(buttonsOf(confirm)).toEqual(['稍後', '現在更新']);
    expect(within(confirm).getByRole('button', { name: '稍後' })).toHaveFocus();
    const now = within(confirm).getByRole('button', { name: '現在更新' });
    expect(now).toHaveAttribute('data-variant', 'destructive');
    await user.click(now);
    await waitFor(() => expect(installUpdate).toHaveBeenCalledTimes(1));
    expect(currentUpdateWait().kind).toBe('idle');
    unmount();
  });

  it('updates now past the work too, and 「稍後」 leaves everything as it was', async () => {
    const connection = await readyConnection();
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    openChat(1, '修正登入流程', START);
    const { confirm, sheet, user, unmount } = await confirmFromSheet(connection);
    await user.click(within(confirm).getByRole('button', { name: '稍後' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(sheet).toBeInTheDocument();
    expect(currentUpdateWait().kind).toBe('idle');
    expect(installUpdate).not.toHaveBeenCalled();

    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));
    const again = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });
    await user.click(within(again).getByRole('button', { name: '現在更新' }));
    await waitFor(() => expect(installUpdate).toHaveBeenCalledTimes(1));
    unmount();
  });

  it('keeps a row and the choice when its turn ends while the dialog is open', async () => {
    const connection = await readyConnection();
    const tabId = openChat(1, '修正登入流程', START);
    const { confirm, unmount } = await confirmFromSheet(connection);
    tell(tabId, END);
    expect(await within(confirm).findByText('這一輪已結束')).toBeInTheDocument();
    expect(confirm).toHaveTextContent('這段對話的這一輪結束了。');
    expect(buttonsOf(confirm)).toEqual(['稍後', '現在更新', '這一輪結束後再更新']);
    unmount();
  });
});

describe('the wait, as the banner and settings show it', () => {
  it('says what it waits for, and stops waiting on request', async () => {
    const connection = await readyConnection();
    const tabId = openChat(1, '修正登入流程', START);
    openChat(2, '整理文件', START);
    waitForTurns(NEXT, false, readChatsInProgress());
    const { user, unmount } = renderWithProviders(
      <>
        <UpdateBanner />
        <UpdateSettingsRow />
      </>,
      { connection },
    );
    await waitFor(() => expect(screen.getAllByText(`這一輪結束後更新到 ${NEXT}`)).toHaveLength(2));
    expect(screen.getAllByText('還在等 2 段對話')).toHaveLength(2);
    tell(tabId, asking('p1'));
    await waitFor(() =>
      expect(screen.getAllByText('還在等 2 段對話，1 段在等你回答')).toHaveLength(2),
    );

    await user.click(screen.getByRole('button', { name: '取消等待' }));
    expect(await screen.findByText(`新版本 ${NEXT} 已下載`)).toBeInTheDocument();
    expect(screen.getByText(`${NEXT} 已下載`)).toBeInTheDocument();
    expect(currentUpdateWait().kind).toBe('idle');
    unmount();
  });

  it('shows even after the plain banner was closed, and in the update sheet', async () => {
    const connection = await readyConnection();
    openChat(1, '修正登入流程', START);
    const { user, unmount } = renderWithProviders(<Window />, { connection });
    expect(await screen.findByText(`新版本 ${NEXT} 已下載`)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(screen.queryByText(`新版本 ${NEXT} 已下載`)).toBeNull();

    waitForTurns(NEXT, false, readChatsInProgress());
    expect(await screen.findByText(`這一輪結束後更新到 ${NEXT}`)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更新…' }));
    const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });
    const status = within(sheet).getByText(`這一輪結束後更新到 ${NEXT}`).closest('[role="status"]');
    expect(status).toHaveTextContent('還在等 1 段對話');
    await user.click(within(sheet).getByRole('button', { name: '取消等待' }));
    expect(within(sheet).queryByText(`這一輪結束後更新到 ${NEXT}`)).toBeNull();
    unmount();
  });
});

describe('installing while a sandbox is being moved', () => {
  it('asks even with no account running, and says that the move is called off', async () => {
    const moving = movingAccount(idleAccount('work'), 'copying');
    const { connection } = stubDisks({
      locations: sampleDiskLocations([moving]),
      accounts: [moving],
    });
    await connection.client.call('update.status', null);
    connection.scenarios.appUpdate('ready');
    const { confirm, unmount } = await confirmFromSheet(connection);
    expect(confirm).toHaveTextContent('正在進行的沙箱搬移會取消，帳號留在原位置，之後可以再搬。');
    expect(confirm).not.toHaveTextContent('執行中的帳號');
    expect(buttonsOf(confirm)).toEqual(['取消', '安裝並重新開啟']);
    unmount();
  });
});
