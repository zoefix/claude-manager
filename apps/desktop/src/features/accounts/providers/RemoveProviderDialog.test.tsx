import { screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceId, Provider } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Button } from '@/ui/Button';
import { toastQueue } from '@/ui/Toast';
import { RemoveProviderDialog } from './RemoveProviderDialog';

function Asking({ id, provider }: { id: InstanceId; provider: Provider }) {
  const view = useInstanceById(id);
  const [isOpen, setIsOpen] = useState(false);
  if (!view) return null;
  return (
    <>
      <Button onPress={() => setIsOpen(true)}>ask</Button>
      <RemoveProviderDialog
        view={view}
        provider={provider}
        isOpen={isOpen}
        onOpenChange={setIsOpen}
        onGone={() => {}}
      />
    </>
  );
}

const SLOTS = { work: 1, personal: 2, research: 4 } as const;

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  toastQueue.clear();
});

/** The window over an account that has both, about one of them. */
async function ask({
  provider = 'claude',
  account = 'personal',
  prepare,
}: {
  provider?: Provider;
  account?: keyof typeof SLOTS;
  prepare?: (connection: MockConnection) => void;
} = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(SLOTS[account], 'signedIn');
  prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const id = ids[account];
  const view = renderWithProviders(<Asking id={id} provider={provider} />, { connection });
  dispose = view.unmount;
  const { user } = view;
  await user.click(await screen.findByRole('button', { name: 'ask' }));
  const dialog = within(await screen.findByRole('alertdialog'));
  const read = () => connection.client.call('instance.get', { instance: id });
  return { user, dialog, call, read, id };
}

const isGone = () => waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

describe('taking Claude out', () => {
  it('says that what it wrote stays, and leaves the account with the other', async () => {
    const { user, dialog, call, read, id } = await ask();
    expect(screen.getByRole('alertdialog', { name: '從 Personal 移除 Claude？' })).toBeVisible();
    expect(dialog.getByText(/Claude Code 和桌面版會一起移除/)).toHaveTextContent(
      '對話記錄、登入資料、設定和技能會留在帳號裡，重新加入後都還在。',
    );
    expect(dialog.getByText('開著的 Claude 對話會先結束。')).toBeVisible();
    expect(dialog.queryByText(/啟動帳號/)).toBeNull();
    await user.click(dialog.getByRole('button', { name: '移除' }));
    expect(call).toHaveBeenCalledWith('instance.removeProvider', {
      instance: id,
      provider: 'claude',
      deletesRecords: false,
    });
    await isGone();
    expect((await read()).instance).toMatchObject({ hasClaude: false, hasCodex: true });
  });

  it('deletes that as well when asked to, and says what stays all the same', async () => {
    const { user, dialog, call, id } = await ask();
    await user.click(
      dialog.getByRole('checkbox', { name: '把 Claude 的對話記錄、登入資料、設定和技能一起刪掉' }),
    );
    expect(dialog.getByText(/沒辦法復原/)).toHaveTextContent(
      '~/.claude 和桌面版裡的對話記錄、登入資料、你寫的設定、CLAUDE.md、技能和外掛都會刪掉，沒辦法復原。共用資料夾裡的對話別的帳號也在用，會留下來。',
    );
    expect(dialog.getByText('~/.claude').tagName).toBe('CODE');
    await user.click(dialog.getByRole('button', { name: '移除並刪除' }));
    expect(call).toHaveBeenCalledWith('instance.removeProvider', {
      instance: id,
      provider: 'claude',
      deletesRecords: true,
    });
    await isGone();
  });

  it.each([
    ['conversations_running', 'Claude 的對話還在執行', /終端機和桌面版裡的也算/],
    ['crew_member', 'Claude 還有協作任務沒做完', /先在協作裡把它的卡移掉/],
    ['crew_lead', 'Claude 正在當駕駛員', /^它正領著「修好『登入』頁」。.*到協作裡停下它/],
    ['only_provider', '這個帳號只有 Claude', /請刪除整個帳號/],
  ] as const)('says why it can’t be, and stays (%s)', async (reason, title, hint) => {
    const { user, dialog, read } = await ask({
      prepare: ({ scenarios }) => scenarios.codex.refuseRemoval(reason),
    });
    await user.click(dialog.getByRole('button', { name: '移除' }));
    const alert = within(await dialog.findByRole('alert'));
    expect(alert.getByText(title)).toBeVisible();
    expect(alert.getByText(hint)).toBeVisible();
    await user.click(dialog.getByRole('button', { name: '取消' }));
    await isGone();
    expect((await read()).instance.hasClaude).not.toBe(false);
  });

  it('starts an account that is stopped first, and a toast names both when it is done', async () => {
    let finish = () => {};
    const { user, dialog, read } = await ask({
      account: 'research',
      prepare: ({ client }) => {
        const real = client.call.bind(client);
        client.call = (async (method: string, params: never) => {
          if (method !== 'instance.removeProvider') return real(method as 'chat.hello', params);
          await new Promise<void>((resolve) => {
            finish = resolve;
          });
          return real('instance.get', { instance: ids.research });
        }) as typeof client.call;
      },
    });
    expect(dialog.getByText('會先啟動帳號，再移除。')).toBeVisible();
    expect(dialog.queryByText(/對話會先結束/)).toBeNull();
    await user.click(dialog.getByRole('button', { name: '移除' }));
    await user.click(await dialog.findByRole('button', { name: '關閉' }));
    await isGone();
    finish();
    expect(await screen.findByText('已從 Research 移除 Claude')).toBeVisible();
    expect((await read()).status.state.kind).toBe('stopped');
  });
});

describe('what a company sees', () => {
  const NO_LONGER = '公司以後看不到這個帳號的使用情況。';

  it('ends with the account’s Claude', async () => {
    const { dialog } = await ask({ account: 'work' });
    expect(dialog.getByText(NO_LONGER)).toBeVisible();
  });

  it.each([
    ['an account of the person’s own', { account: 'personal', provider: 'claude' }],
    ['the Codex of a company’s account', { account: 'work', provider: 'codex' }],
  ] as const)('is not spoken of for %s', async (_, which) => {
    const { dialog } = await ask(which);
    expect(dialog.queryByText(NO_LONGER)).toBeNull();
  });
});

it.each([
  ['claude', 'Claude 沒有移除乾淨'],
  ['codex', 'Codex 沒有移除乾淨'],
] as const)('says so where taking it out fails (%s)', async (provider, title) => {
  const { user, dialog } = await ask({
    provider,
    prepare: ({ scenarios }) => scenarios.codex.refuseRemoval('fails'),
  });
  await user.click(dialog.getByRole('button', { name: '移除' }));
  const alert = within(await dialog.findByRole('alert'));
  expect(alert.getByText(title)).toBeVisible();
});
