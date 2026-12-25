import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ClaudeVersionGroup } from './ClaudeVersionGroup';
import { GeneralSection } from './GeneralSection';

function General({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? <GeneralSection view={view} /> : null;
}

function render(id: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<General id={id} />, { connection });
  return { ...view, connection, call };
}

const group = () => screen.getByRole('group', { name: '版本' });
const choice = () => within(group()).getByRole('button', { name: /Claude Code$/ });
const field = () => within(group()).getByRole('textbox', { name: '版本號碼' });

async function pick(user: ReturnType<typeof render>['user'], option: string) {
  await user.click(choice());
  await user.click(await screen.findByRole('option', { name: option }));
}

async function saved(connection: MockConnection, id: string) {
  return (await connection.client.call('instance.get', { instance: id })).instance.claudeVersion;
}

/** Leaves the field the way a click elsewhere in the group does. */
async function leave(user: ReturnType<typeof render>['user']) {
  await user.click(within(group()).getByRole('heading', { name: '版本' }));
}

const updates = (call: ReturnType<typeof render>['call']) =>
  call.mock.calls.filter(([method]) => method === 'instance.update').map(([, params]) => params);

describe('the account’s Claude Code version in its settings', () => {
  it('sits with Claude’s settings in 一般, with what Linux runs now, following the latest', async () => {
    const { unmount } = render(ids.work);
    expect(await screen.findByRole('heading', { name: '版本' })).toBeInTheDocument();
    expect(choice()).toHaveTextContent('最新版（自動更新）');
    expect(within(group()).queryByRole('textbox')).toBeNull();
    expect(within(group()).getByText('目前安裝')).toBeVisible();
    expect(within(group()).getByText('2.1.331')).toBeVisible();
    expect(within(group()).queryByText('下次啟動帳號時套用')).toBeNull();
    unmount();
  });

  it('pins a version on Enter, says it waits for the next start, and goes back to latest', async () => {
    const { user, connection, call, unmount } = render(ids.work);
    await screen.findByRole('heading', { name: '版本' });

    await pick(user, '指定版本');
    expect(field()).toHaveAttribute('placeholder', '2.1.331');
    expect(field()).toHaveAccessibleDescription(
      '指定的版本會固定，不會自動更新；桌面版的 Code 分頁用自己的一份，不受影響',
    );
    // Picking 指定版本 alone changes nothing yet.
    expect(updates(call)).toEqual([]);

    await user.type(field(), '2.1.330{Enter}');
    await waitFor(() =>
      expect(updates(call)).toEqual([
        { id: ids.work, patch: { claudeVersion: { kind: 'pin', value: '2.1.330' } } },
      ]),
    );
    expect(await saved(connection, ids.work)).toBe('2.1.330');
    expect(await within(group()).findByText('下次啟動帳號時套用')).toBeVisible();
    expect(choice()).toHaveAccessibleDescription('下次啟動帳號時套用');
    // Linux keeps what this start installed until then.
    expect(within(group()).getByText('2.1.331')).toBeVisible();
    // Leaving the field afterwards sends nothing more.
    await leave(user);
    expect(updates(call)).toHaveLength(1);

    await pick(user, '最新版（自動更新）');
    await waitFor(() => expect(updates(call)).toHaveLength(2));
    expect(updates(call)[1]).toEqual({
      id: ids.work,
      patch: { claudeVersion: { kind: 'latest' } },
    });
    await waitFor(async () => expect(await saved(connection, ids.work)).toBeUndefined());
    await waitFor(() => expect(within(group()).queryByText('下次啟動帳號時套用')).toBeNull());
    expect(within(group()).queryByRole('textbox')).toBeNull();
    unmount();
  });

  it('saves a version when the field is left, and only a version that would be taken', async () => {
    const { user, connection, call, unmount } = render(ids.research);
    await screen.findByRole('heading', { name: '版本' });
    // Stopped: nothing runs, so nothing is installed and nothing waits.
    expect(within(group()).queryByText('目前安裝')).toBeNull();

    await pick(user, '指定版本');
    await user.type(field(), '2.1');
    await leave(user);
    expect(within(group()).getByText('請輸入像 2.1.325 這樣的版本號碼。')).toBeVisible();
    expect(field()).toHaveAttribute('aria-invalid', 'true');

    await user.clear(field());
    expect(within(group()).queryByText(/版本號碼。$/)).toBeNull();
    await user.type(field(), '2.1.300{Enter}');
    expect(within(group()).getByText('版本太舊，最低支援 2.1.325。')).toBeVisible();
    expect(updates(call)).toEqual([]);

    // Esc puts back what was saved: nothing yet.
    await user.type(field(), '{Escape}');
    expect(field()).toHaveValue('');
    expect(within(group()).queryByText(/太舊/)).toBeNull();

    await user.type(field(), ' 2.1.1000 ');
    await leave(user);
    await waitFor(() =>
      expect(updates(call)).toEqual([
        { id: ids.research, patch: { claudeVersion: { kind: 'pin', value: '2.1.1000' } } },
      ]),
    );
    expect(await saved(connection, ids.research)).toBe('2.1.1000');
    expect(field()).toHaveValue('2.1.1000');
    expect(within(group()).queryByText('下次啟動帳號時套用')).toBeNull();
    unmount();
  });

  it('asks for a version when 指定版本 is left without one, as the create sheet does', async () => {
    const { user, call, unmount } = render(ids.research);
    await screen.findByRole('heading', { name: '版本' });
    await pick(user, '指定版本');
    await user.click(field());
    await leave(user);
    expect(within(group()).getByText('請輸入版本號碼。')).toBeVisible();
    expect(field()).toHaveAttribute('aria-invalid', 'true');
    await user.type(field(), '{Enter}');
    expect(within(group()).getByText('請輸入版本號碼。')).toBeVisible();
    expect(updates(call)).toEqual([]);
    unmount();
  });

  it('says on the field when this start found no such version', async () => {
    const work = sampleInstance('work');
    const view: InstanceView = {
      ...work,
      instance: { ...work.instance, claudeVersion: '2.1.999' },
      status: {
        ...work.status,
        setup: {
          kind: 'failed',
          error: apiError('claude_version_unavailable', 'no such release', {
            account: 'Work',
            version: '2.1.999',
          }),
        },
        claudeCode: { pinned: '2.1.999' },
      },
    };
    const { unmount } = renderWithProviders(<ClaudeVersionGroup view={view} />);
    await screen.findByRole('heading', { name: '版本' });
    expect(choice()).toHaveTextContent('指定版本');
    expect(field()).toHaveValue('2.1.999');
    expect(within(group()).getByText('Claude Code 沒有 2.1.999 這個版本。')).toBeVisible();
    // Nothing is installed to report, and the setting matches this start.
    expect(within(group()).queryByText('目前安裝')).toBeNull();
    expect(within(group()).queryByText('下次啟動帳號時套用')).toBeNull();
    unmount();
  });
});
