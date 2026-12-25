import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { useInstanceById } from '@/ipc/queries';
import { renderWithProviders } from '@/test/renderWithProviders';
import { GeneralSection } from '../GeneralSection';
import { PersonalizationSection } from '../personalization/PersonalizationSection';
import { TASK_LIMIT_LADDER, taskLimitNumbers } from './taskLimitChoices';

const LADDER = [
  '1',
  '2',
  '4',
  '6',
  '8',
  '12',
  '16',
  '24',
  '32',
  '48',
  '64',
  '96',
  '128',
  '192',
  '256',
  '384',
  '512',
  '768',
  '1024',
];

function General({ id }: { id: string }) {
  const view = useInstanceById(id);
  return view ? <GeneralSection view={view} /> : null;
}

function render(connection: MockConnection, id = ids.research) {
  return renderWithProviders(<General id={id} />, { connection });
}

const limitButton = () => screen.findByRole('button', { name: /上限$/ });
const options = () => screen.getAllByRole('option').map((option) => option.textContent);

async function account(connection: MockConnection, id = ids.research) {
  return (await connection.client.call('instance.get', { instance: id })).instance;
}

async function setLimit(connection: MockConnection, value: number, id = ids.research) {
  await connection.client.call('instance.update', {
    id,
    patch: { taskLimit: { kind: 'set', value } },
  });
}

describe('the numbers offered', () => {
  it('are a ladder up to 1024, with a number set elsewhere in its place', () => {
    expect(TASK_LIMIT_LADDER.map(String)).toEqual(LADDER);
    expect(taskLimitNumbers('auto')).toEqual(TASK_LIMIT_LADDER);
    expect(taskLimitNumbers(16)).toEqual(TASK_LIMIT_LADDER);
    expect(taskLimitNumbers(5)).toEqual([1, 2, 4, 5, 6, ...TASK_LIMIT_LADDER.slice(4)]);
    expect(taskLimitNumbers(1000)).toEqual([...TASK_LIMIT_LADDER.slice(0, -1), 1000, 1024]);
  });
});

describe('the account’s tasks at once', () => {
  it('are in 一般, automatic until set, and can be set while Linux is stopped', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = render(connection);

    const limit = await limitButton();
    expect(limit).toHaveTextContent('自動');
    expect(limit).toHaveAccessibleDescription(
      '自動：不另設上限。協作任務依成員卡的同時數，子對話照舊。',
    );
    expect(screen.getByRole('heading', { name: '同時進行的任務' })).toBeInTheDocument();
    expect(
      screen.getByText(
        'Claude 自己開的子對話、正在跑的協作任務，合起來同時最多幾個；你手動開的對話不受限制。',
      ),
    ).toBeInTheDocument();
    expect(limit).toBeEnabled();
    unmount();
    connection.dispose();
  });

  it('are no longer in 個性化', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const view = (await connection.client.call('instance.list', null)).find(
      (candidate) => candidate.instance.id === ids.research,
    );
    if (!view) throw new Error('missing test account');
    const { unmount } = renderWithProviders(<PersonalizationSection view={view} />, {
      connection,
    });
    await screen.findByText('沙箱沒有在執行');
    expect(screen.queryByRole('heading', { name: '同時進行的任務' })).toBeNull();
    expect(screen.queryByRole('button', { name: /上限$/ })).toBeNull();
    unmount();
    connection.dispose();
  });

  it('offer 自動 and the ladder, and apply a number at once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const first = render(connection);

    await first.user.click(await limitButton());
    expect(options()).toEqual(['自動', ...LADDER]);
    await first.user.click(screen.getByRole('option', { name: '96' }));

    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { taskLimit: { kind: 'set', value: 96 } },
    });
    await waitFor(async () => expect(await limitButton()).toHaveTextContent('96'));
    expect((await account(connection)).taskLimit).toBe(96);
    first.unmount();

    const second = render(connection);
    expect(await limitButton()).toHaveTextContent('96');
    second.unmount();
    connection.dispose();
  });

  it('show a number set elsewhere as itself, in order, and keep it when picked again', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await setLimit(connection, 5);
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = render(connection);

    const limit = await limitButton();
    expect(limit).toHaveTextContent('5');
    await user.click(limit);
    expect(options()).toEqual(['自動', '1', '2', '4', '5', '6', ...LADDER.slice(4)]);
    expect(screen.getByRole('option', { name: '5' })).toHaveAttribute('aria-selected', 'true');
    await user.click(screen.getByRole('option', { name: '5' }));
    expect(call).not.toHaveBeenCalledWith('instance.update', expect.anything());

    await user.click(limit);
    await user.click(screen.getByRole('option', { name: '1024' }));
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { taskLimit: { kind: 'set', value: 1024 } },
    });
    await waitFor(async () => expect(await limitButton()).toHaveTextContent('1024'));
    await user.click(await limitButton());
    expect(options()).toEqual(['自動', ...LADDER]);
    unmount();
    connection.dispose();
  });

  it('go back to automatic, which leaves the limit out', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await setLimit(connection, 5);
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = render(connection);

    const limit = await limitButton();
    await user.click(limit);
    await user.click(screen.getByRole('option', { name: '自動' }));

    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { taskLimit: { kind: 'auto' } },
    });
    await waitFor(async () => expect(await limitButton()).toHaveTextContent('自動'));
    expect('taskLimit' in (await account(connection))).toBe(false);
    unmount();
    connection.dispose();
  });

  it('go back to what they were when the change is refused, and say why once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const native = connection.client.call.bind(connection.client);
    connection.client.call = ((method, params) =>
      method === 'instance.update'
        ? Promise.reject(
            new DaemonError(apiError('invalid_request', 'taskLimit must be 1 to 1024')),
          )
        : native(method, params)) as typeof connection.client.call;
    const { user, unmount } = render(connection);

    await user.click(await limitButton());
    await user.click(screen.getByRole('option', { name: '4' }));

    expect(await screen.findAllByText('要求的內容不正確')).toHaveLength(1);
    expect(await limitButton()).toHaveTextContent('自動');
    expect('taskLimit' in (await account(connection))).toBe(false);
    unmount();
    connection.dispose();
  });

  it('take any whole number from 1 to 1024 in the mock daemon, as in the real one', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    for (const value of [0, 1025, 2.5, -1]) {
      await expect(setLimit(connection, value)).rejects.toMatchObject({
        apiError: { code: 'invalid_request', message: 'taskLimit must be 1 to 1024' },
      });
    }
    expect('taskLimit' in (await account(connection))).toBe(false);
    for (const value of [1, 5, 1000, 1024]) {
      await setLimit(connection, value);
      expect((await account(connection)).taskLimit).toBe(value);
    }
    connection.dispose();
  });
});
