import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { goThrough } from '@/features/proxies/proxyTestKit';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { stubDisks } from '@/test/disks';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DeleteAccountDialog } from './DeleteAccountDialog';
import { answerDisks, missingFor, placesWith, T7 } from './disk/missingDiskTestKit';

async function openDialog(connection?: MockConnection) {
  const onOpenChange = vi.fn();
  const view = renderWithProviders(
    <DeleteAccountDialog isOpen onOpenChange={onOpenChange} instanceId={ids.research} />,
    { connection },
  );
  await screen.findByRole('alertdialog', { name: '刪除「Research」？' }, { timeout: 3000 });
  return { ...view, onOpenChange };
}

describe('DeleteAccountDialog', () => {
  it('explains what goes away and what stays, with focus on the safe choice', async () => {
    const { unmount } = await openDialog();
    expect(screen.getByText(/會刪除 Research 的沙箱與其中的資料/)).toBeInTheDocument();
    expect(screen.getByText(/Mac 上的資料夾不受影響/)).toBeInTheDocument();
    // Taipei is used by Research alone, so deleting it too is offered.
    expect(
      screen.getByRole('checkbox', { name: '同時刪除代理伺服器「Taipei」' }),
    ).not.toBeChecked();
    await waitFor(() => expect(screen.getByRole('button', { name: '取消' })).toHaveFocus());
    unmount();
  });

  it('says that the Codex conversations kept on this computer go too, where there may be any', async () => {
    const said = '留在這台電腦上的 Codex 對話也會一起刪除。';
    const claudes = await openDialog();
    expect(screen.queryByText(said)).toBeNull();
    claudes.unmount();

    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.codex.play(4, 'signedIn');
    const { unmount } = await openDialog(connection);
    expect(screen.getByText(said)).toBeVisible();
    unmount();
  });

  it('says when the sandbox can only go later, with the disk that is missing', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    answerDisks(connection, () => placesWith(missingFor()));
    const { unmount } = await openDialog(connection);
    expect(
      await screen.findByText('磁碟「T7」沒接上，上面那一份會在下次接上時刪除。'),
    ).toBeVisible();
    unmount();
  });

  it.each([
    [false, 1],
    [true, 0],
  ])('says so of what a move left there, used elsewhere: %s', async (isUsedElsewhere, lines) => {
    const oldDisk = { path: T7, bytes: 1, canGoBack: false, isUsedElsewhere };
    const { instance, status } = sampleInstance('research');
    const { connection } = stubDisks({
      locations: placesWith(missingFor(), []),
      accounts: [{ instance, status: { ...status, oldDisk } }],
    });
    const { queryClient, unmount } = await openDialog(connection);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.diskLocations)).toBeDefined());
    expect(screen.queryAllByText(/^磁碟「T7」沒接上/)).toHaveLength(lines);
    unmount();
  });

  it('says nothing of a missing disk that holds other accounts', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked = answerDisks(connection, () => placesWith(missingFor(), [ids.work]));
    const { unmount } = await openDialog(connection);
    await waitFor(() => expect(asked).toHaveBeenCalled());
    expect(screen.queryByText(/磁碟「T7」/)).toBeNull();
    unmount();
  });

  it('enables deletion only once the exact command is typed', async () => {
    const { user, unmount } = await openDialog();
    const confirm = screen.getByRole('button', { name: '刪除帳號' });
    const field = screen.getByRole('textbox', { name: '輸入 claude4 以確認' });
    expect(confirm).toBeDisabled();
    await user.type(field, 'Claude4');
    expect(confirm).toBeDisabled();
    await user.clear(field);
    await user.type(field, 'claude4');
    expect(confirm).toBeEnabled();
    unmount();
  });

  it('leaves a proxy that another one goes through', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await goThrough(connection, ids.seoul, ids.taipei);
    const { queryClient, unmount } = await openDialog(connection);
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.proxies)).toHaveLength(5));
    expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
    unmount();
  });

  it('deletes the account and its proxy when asked, then closes', async () => {
    const { user, connection, onOpenChange, unmount } = await openDialog();
    await user.click(screen.getByRole('checkbox', { name: '同時刪除代理伺服器「Taipei」' }));
    await user.type(screen.getByRole('textbox', { name: '輸入 claude4 以確認' }), 'claude4');
    await user.click(screen.getByRole('button', { name: '刪除帳號' }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false), { timeout: 4000 });
    const accounts = await connection.client.call('instance.list', null);
    expect(accounts.map((view) => view.instance.name)).not.toContain('Research');
    const proxies = await connection.client.call('proxy.list', null);
    expect(proxies.map((proxy) => proxy.name)).not.toContain('Taipei');
    unmount();
  });
});
