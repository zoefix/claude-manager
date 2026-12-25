import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import type { CodexSigningIn, InstanceView } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useCodexSignIn } from './useCodexSignIn';

function Flow({ view }: { view: InstanceView }) {
  const { step, isStopped, start, cancel } = useCodexSignIn(view);
  return (
    <>
      <button type="button" onClick={() => start('browser')}>
        start
      </button>
      <button type="button" onClick={cancel}>
        cancel
      </button>
      <output data-held={view.status.codex?.signingIn !== undefined}>
        {isStopped ? 'stopped' : (step?.kind ?? 'nothing')}
      </output>
    </>
  );
}

function Personal() {
  const view = useInstanceById(ids.personal);
  return view ? <Flow view={view} /> : null;
}

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

async function open() {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.codex.play(2, 'signedOut');
  connection.scenarios.codex.signInEnds('waits');
  const { user, unmount } = renderWithProviders(<Personal />, { connection });
  dispose = unmount;
  const press = async (name: string) => user.click(await screen.findByRole('button', { name }));
  const stands = (what: string) =>
    waitFor(() => expect(screen.getByRole('status')).toHaveTextContent(what));
  return { connection, press, stands };
}

describe('a sign-in to Codex that is gone', () => {
  it('did not stop by itself where it was called off right here', async () => {
    const { press, stands } = await open();
    await press('start');
    await stands('waiting');
    await press('cancel');
    await waitFor(() => expect(screen.getByRole('status')).toHaveAttribute('data-held', 'false'));
    expect(screen.getByRole('status')).toHaveTextContent('nothing');
  });

  it('is not the one asked for since, of which the service’s word may come late', async () => {
    const { connection, press, stands } = await open();
    const { client, scenarios } = connection;
    await press('start');
    await stands('waiting');
    await client.call('codex.cancelSignIn', { instance: ids.personal });
    await stands('stopped');
    // Something else about the account is heard of first, and the answer overtakes the event.
    const real = client.call.bind(client);
    client.call = (async (method: string, params: never) => {
      if (method !== 'codex.signIn') return real(method as 'instance.get', params);
      scenarios.codex.play(2, 'signedOut');
      const { status } = await real('instance.get', { instance: ids.personal });
      const signingIn: CodexSigningIn = {
        way: 'browser',
        step: { kind: 'starting', isPreparingBrowser: false },
        startedAt: new Date().toISOString(),
      };
      return { ...status.codex, signingIn };
    }) as typeof client.call;
    await press('start');
    await stands('nothing');
  });
});
