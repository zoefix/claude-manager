import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Capability } from '../../types';
import { createMockConnection, type MockConnection } from '..';
import { ids } from '../fixtures';
import { MOCK_CODEX_EMAIL } from './cases';

let connection: MockConnection;
afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** What `asked` came to, once all it set off is over: an account takes seconds to start. */
async function settled<T>(asked: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(60_000);
  return asked;
}

function connect() {
  connection = createMockConnection({ live: false, latency: 0 });
  return connection;
}

const statusOf = async (instance: string) =>
  (await connection.client.call('instance.get', { instance })).status.codex;

describe('the simulated Codex', () => {
  it('is among what the background service says it can do, to a window that knows it', async () => {
    const { client } = connect();
    const hello = async (capabilities: Capability[]) =>
      (await client.call('chat.hello', { protocol: 1, capabilities })).capabilities;
    expect(await hello(['images', 'codex'])).toContain('codex');
    expect(await hello(['images'])).not.toContain('codex');
  });

  it('is installed at once where the account runs, and leaves it as it was', async () => {
    const { client } = connect();
    const before = await client.call('instance.get', { instance: ids.personal });
    const view = await client.call('instance.addProvider', {
      instance: ids.personal,
      provider: 'codex',
    });
    expect(view.instance).toMatchObject({ hasClaude: true, hasCodex: true });
    await vi.waitFor(async () =>
      expect(await statusOf(ids.personal)).toMatchObject({
        setup: { kind: 'ready' },
        signIn: { kind: 'signedOut' },
      }),
    );
    const { status } = await client.call('instance.get', { instance: ids.personal });
    expect({ ...status, codex: undefined }).toEqual({ ...before.status, codex: undefined });
  });

  it('waits for the next start of a stopped account, and does not start it', async () => {
    vi.useFakeTimers();
    const { client } = connect();
    await settled(
      client.call('instance.addProvider', { instance: ids.research, provider: 'codex' }),
    );
    const { status } = await settled(client.call('instance.get', { instance: ids.research }));
    expect(status.state.kind).toBe('stopped');
    expect(status.codex?.setup).toEqual({ kind: 'waiting' });
    await settled(client.call('instance.start', { instance: ids.research, wait: true }));
    expect((await settled(statusOf(ids.research)))?.setup).toEqual({ kind: 'ready' });
  });

  it('is installed again by asking once more, only where that had failed', async () => {
    const { client, scenarios } = connect();
    scenarios.codex.failNextInstall();
    const add = () =>
      client.call('instance.addProvider', { instance: ids.personal, provider: 'codex' });
    await add();
    await vi.waitFor(async () => expect((await statusOf(ids.personal))?.setup.kind).toBe('failed'));
    await add();
    await vi.waitFor(async () =>
      expect((await statusOf(ids.personal))?.setup).toEqual({ kind: 'ready' }),
    );
    expect((await add()).status.codex?.setup).toEqual({ kind: 'ready' });
  });

  it('goes back to waiting when the account stops under it', async () => {
    const { client, scenarios } = connect();
    scenarios.codex.play(2, 'installing');
    await client.call('instance.stop', { instance: ids.personal, force: true });
    expect((await statusOf(ids.personal))?.setup).toEqual({ kind: 'waiting' });
  });

  it('starts the account to sign in, and drops the sign-in when it stops', async () => {
    vi.useFakeTimers();
    const { client, scenarios } = connect();
    scenarios.codex.play(4, 'signedOut');
    scenarios.codex.signInEnds('waits');
    const signIn = client.call('codex.signIn', { instance: ids.research, way: 'browser' });
    await vi.advanceTimersByTimeAsync(1);
    expect((await signIn).signingIn?.step).toEqual({ kind: 'starting', isPreparingBrowser: false });
    await vi.advanceTimersByTimeAsync(60_000);
    expect((await settled(statusOf(ids.research)))?.signingIn?.step).toEqual({ kind: 'waiting' });
    await settled(client.call('instance.stop', { instance: ids.research, force: true }));
    expect((await settled(statusOf(ids.research)))?.signingIn).toBeUndefined();
  });

  it('never has its email where Claude’s sign-in shows', async () => {
    const { client, scenarios } = connect();
    const before = await client.call('instance.get', { instance: ids.personal });
    scenarios.codex.play(2, 'signedIn');
    const { status } = await client.call('instance.get', { instance: ids.personal });
    expect(status.signedInAs).toBe(before.status.signedInAs);
    expect(status.engines).toEqual(before.status.engines);
    expect(JSON.stringify({ ...status, codex: undefined })).not.toContain(MOCK_CODEX_EMAIL);
  });

  it('refuses what an account without it can’t do, and to read a stopped one', async () => {
    const { client, scenarios } = connect();
    await expect(
      client.call('codex.signIn', { instance: ids.personal, way: 'browser' }),
    ).rejects.toMatchObject({ apiError: { code: 'provider_missing' } });
    scenarios.codex.play(4, 'signedIn');
    await expect(client.call('codex.refresh', { instance: ids.research })).rejects.toMatchObject({
      apiError: { code: 'instance_not_running' },
    });
  });

  it.each([null, 'settingsBroken'] as const)(
    'has a service that did not start tried again (%s)',
    async (failure) => {
      const { client, scenarios } = connect();
      scenarios.codex.play(2, 'serverFailed');
      scenarios.codex.failChats(failure);
      const status = await client.call('codex.refresh', { instance: ids.personal });
      expect(status).toMatchObject(
        failure
          ? { setup: { kind: 'failed', error: { code: 'codex_settings_broken' } } }
          : { setup: { kind: 'ready' }, signIn: { kind: 'signedOut' } },
      );
      expect(await statusOf(ids.personal)).toEqual(status);
    },
  );

  it('is only installed once the account of a service that did not start has stopped', async () => {
    const { client, scenarios } = connect();
    scenarios.codex.play(2, 'settingsBroken');
    await client.call('instance.stop', { instance: ids.personal, force: true });
    expect(await statusOf(ids.personal)).toMatchObject({
      setup: { kind: 'ready' },
      signIn: { kind: 'signedIn' },
    });
  });

  it('is taken out of a stopped account once that was started, which goes on running', async () => {
    vi.useFakeTimers();
    const { client, scenarios } = connect();
    scenarios.codex.play(4, 'signedIn');
    const remove = () =>
      client.call('instance.removeProvider', {
        instance: ids.research,
        provider: 'codex',
        deletesRecords: false,
      });
    // Nothing is taken out where the account does not start, and asking again goes on.
    scenarios.failNextStart(4);
    const refused = expect(remove()).rejects.toMatchObject({
      apiError: { code: 'proxy_timeout' },
    });
    await vi.advanceTimersByTimeAsync(60_000);
    await refused;
    expect((await settled(statusOf(ids.research)))?.signIn.kind).toBe('signedIn');
    const { instance, status } = await settled(remove());
    expect(instance.hasCodex).toBe(false);
    expect(status.state.kind).toBe('running');
  });

  it('is refused before anything starts where it can’t be taken out', async () => {
    const { client, scenarios } = connect();
    scenarios.codex.play(4, 'signedIn');
    scenarios.codex.refuseRemoval('crew_member');
    await expect(
      client.call('instance.removeProvider', {
        instance: ids.research,
        provider: 'codex',
        deletesRecords: true,
      }),
    ).rejects.toMatchObject({
      apiError: { code: 'invalid_request', params: { reason: 'crew_member' } },
    });
    const { status } = await client.call('instance.get', { instance: ids.research });
    expect(status.state.kind).toBe('stopped');
  });

  it.each([
    ['installing', null, 'codex_not_installed'],
    ['installFailed', null, 'codex_not_installed'],
    ['serverFailed', null, 'codex_server_failed'],
    ['settingsBroken', null, 'codex_settings_broken'],
    ['signedOut', null, 'codex_signed_out'],
    ['ended', null, 'codex_signed_out'],
    ['leftBehind', null, 'codex_signed_out'],
    ['signedIn', 'serverFailed', 'codex_server_failed'],
    ['signedIn', 'settingsBroken', 'codex_settings_broken'],
    ['signedIn', null, undefined],
  ] as const)('says why no conversation opens (%s, %s)', (which, failure, code) => {
    const { codex } = connect().scenarios;
    codex.play(2, which);
    codex.failChats(failure);
    expect(codex.chatRefusal(ids.personal)?.code).toBe(code);
  });

  it('offers models once it is installed', async () => {
    const { client, scenarios } = connect();
    scenarios.codex.play(2, 'waiting');
    const models = () => client.call('codex.models', { instance: ids.personal });
    expect((await models()).models).toEqual([]);
    scenarios.codex.play(2, 'signedIn');
    const { models: offered, defaultModel } = await models();
    expect(offered.map((model) => model.id)).toContain(defaultModel);
  });
});
