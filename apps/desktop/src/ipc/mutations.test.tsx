import { act, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { createMockConnection } from './mock';
import { useInstanceMutation } from './mutations';
import { useInstanceById } from './queries';
import type { InstanceView } from './types';

function Account() {
  const view = useInstanceById(ids.research);
  const { mutate, isSuccess } = useInstanceMutation('instance.update');
  if (!view) return null;
  const { environment, isTimezoneSettled } = view.instance;
  return (
    <button
      type="button"
      onClick={() => mutate({ id: ids.research, patch: { proxyId: ids.tokyo } })}
    >
      {environment.timezone} {isTimezoneSettled ? 'confirmed' : 'open'}{' '}
      {isSuccess ? 'answered' : 'waiting'}
    </button>
  );
}

type Answer = (first: InstanceView, now: InstanceView) => InstanceView;

it.each<[string, Answer]>([
  ['another time zone', (first) => first],
  [
    // Which leaves `updatedAt` as it was.
    'that the time zone is right already',
    (_, now) => ({ ...now, instance: { ...now.instance, isTimezoneSettled: false } }),
  ],
])('keeps %s when the answer to the change before arrives later', async (_, answerOf) => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  let arrive = () => {};
  const arrived = new Promise<void>((resolve) => {
    arrive = resolve;
  });
  connection.client.call = (async (method, params) => {
    const answer = await original(method, params);
    if (method !== 'instance.update') return answer;
    await arrived;
    const now = await original('instance.get', { instance: ids.research });
    return answerOf(answer as InstanceView, now);
  }) as typeof connection.client.call;
  const { user, unmount } = renderWithProviders(<Account />, { connection });
  await user.click(await screen.findByRole('button', { name: 'Asia/Taipei open waiting' }));

  // The background service finds out where the new proxy exits a moment later.
  const found = { name: 'Asia/Tokyo confirmed waiting' };
  await screen.findByRole('button', found, { timeout: 3000 });
  await act(async () => arrive());
  const button = await screen.findByRole('button', { name: /answered$/ });
  expect(button).toHaveTextContent('Asia/Tokyo confirmed');
  unmount();
});

function RestartHint() {
  const view = useInstanceById(ids.work);
  const { mutate, isSuccess } = useInstanceMutation('instance.update');
  if (!view) return null;
  return (
    <button
      type="button"
      onClick={() => mutate({ id: ids.work, patch: { resources: { memoryMib: 6144 } } })}
    >
      {view.instance.resources.memoryMib} {view.status.pendingRestart ? 'restart' : 'current'}{' '}
      {isSuccess ? 'answered' : 'waiting'}
    </button>
  );
}

it('shows what an event says of the account after the answer', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { client } = connection;
  const [call, subscribe] = [client.call.bind(client), client.subscribe.bind(client)];
  const listeners = new Set<Parameters<typeof client.subscribe>[0]>();
  client.subscribe = (listener) => {
    listeners.add(listener);
    // The mock would tell of the change before it answers.
    return subscribe((event) => event.event === 'instance.changed' || listener(event));
  };
  let now: InstanceView['status'] | undefined;
  client.call = (async (method, params) => {
    const answer = await call(method, params);
    if (method !== 'instance.update') return answer;
    const view = answer as InstanceView;
    now = view.status;
    return { ...view, status: { ...now, pendingRestart: false } };
  }) as typeof client.call;
  const { user, unmount } = renderWithProviders(<RestartHint />, { connection });
  await user.click(await screen.findByRole('button', { name: /current waiting$/ }));
  await screen.findByRole('button', { name: '6144 current answered' });

  const status = now as InstanceView['status'];
  act(() => {
    for (const tell of listeners) {
      tell({ event: 'instance.status', data: { instance: ids.work, status } });
    }
  });
  expect(await screen.findByRole('button', { name: '6144 restart answered' })).toBeVisible();
  unmount();
});

it('keeps the status an event brought when the answer was made before it', async () => {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client);
  connection.client.call = (async (method, params) => {
    const answer = await original(method, params);
    if (method !== 'instance.update') return answer;
    const view = answer as InstanceView;
    return { ...view, status: { ...view.status, pendingRestart: false } };
  }) as typeof connection.client.call;
  const { user, unmount } = renderWithProviders(<RestartHint />, { connection });
  await user.click(await screen.findByRole('button', { name: /current waiting$/ }));
  const button = await screen.findByRole('button', { name: /answered$/ });
  expect(button).toHaveTextContent('6144 restart answered');
  unmount();
});
