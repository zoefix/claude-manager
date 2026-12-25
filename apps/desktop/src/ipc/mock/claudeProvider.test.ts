import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { SetupState } from '../types';
import { createMockConnection, type MockConnection } from '.';
import { ids } from './fixtures';

let connection: MockConnection;
beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
});
afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** What `asked` came to, once all it set off is over. */
async function settled<T>(asked: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(120_000);
  return asked;
}

const account = (id: string) => settled(connection.client.call('instance.get', { instance: id }));

const remove = (id: string, deletesRecords = false) =>
  settled(
    connection.client.call('instance.removeProvider', {
      instance: id,
      provider: 'claude',
      deletesRecords,
    }),
  );

const add = (id: string) =>
  settled(connection.client.call('instance.addProvider', { instance: id, provider: 'claude' }));

/** The steps an account's setup goes through from now on. */
function stepsOf(id: string): () => string[] {
  const steps: string[] = [];
  const note = (setup: SetupState | undefined) => {
    const step = setup?.kind === 'running' ? setup.step : setup?.kind;
    if (step && steps.at(-1) !== step) steps.push(step);
  };
  connection.client.subscribe((event) => {
    if (event.event === 'instance.status' && event.data.instance === id) {
      note(event.data.status.setup);
    }
  });
  return () => steps;
}

describe('the simulated Claude', () => {
  it('is taken out and added back, with who was signed in to it', async () => {
    connection.scenarios.codex.play(2, 'signedIn');
    const before = await account(ids.personal);
    const { instance, status } = await remove(ids.personal);
    expect(instance).toMatchObject({ hasClaude: false, hasCodex: true });
    expect(status).toMatchObject({ signedInAs: null, state: { kind: 'running' } });
    expect(status.engines).toBeUndefined();
    expect(status.claudeCode).toBeUndefined();
    expect(status.codex).toEqual(before.status.codex);
    const steps = stepsOf(ids.personal);
    expect((await add(ids.personal)).instance.hasClaude).toBe(true);
    // The rest of its Linux is there: Claude Code alone is installed.
    expect(steps()).toEqual(['done', 'claudeCode', 'done']);
    const { signedInAs, claudeCode, engines } = (await account(ids.personal)).status;
    expect({ signedInAs, claudeCode, engines }).toEqual({
      signedInAs: before.status.signedInAs,
      claudeCode: before.status.claudeCode,
      engines: before.status.engines,
    });
  });

  it('takes its conversations off the list with it, and puts them back', async () => {
    connection.scenarios.codex.play(2, 'signedIn');
    const listed = async () => {
      const asked = connection.client.call('conversations.index', { instance: ids.personal });
      const { conversations } = await settled(asked);
      return conversations.map(({ session, provider }) => ({ session, provider }));
    };
    const before = await listed();
    const codexs = before.filter(({ provider }) => provider === 'codex');
    expect(codexs.length).toBeGreaterThan(0);
    expect(before.length).toBeGreaterThan(codexs.length);
    await remove(ids.personal);
    expect(await listed()).toEqual(codexs);
    await add(ids.personal);
    expect(await listed()).toEqual(before);
  });

  it('has nobody signed in where that was deleted', async () => {
    connection.scenarios.codex.play(2, 'signedIn');
    await remove(ids.personal, true);
    await add(ids.personal);
    const { status } = await account(ids.personal);
    expect(status.signedInAs).toBeNull();
    expect(status.claudeCode?.version).toBeDefined();
  });

  it('waits for the next start of a stopped account, and does not start it', async () => {
    connection.scenarios.codex.play(4, 'signedIn');
    await remove(ids.research);
    await settled(connection.client.call('instance.stop', { instance: ids.research, force: true }));
    await add(ids.research);
    const { status } = await account(ids.research);
    expect(status).toMatchObject({ state: { kind: 'stopped' }, signedInAs: null });
    const steps = stepsOf(ids.research);
    await settled(connection.client.call('instance.start', { instance: ids.research, wait: true }));
    expect(steps()).toEqual(['pending', 'claudeCode', 'done']);
    expect((await account(ids.research)).status.signedInAs).toBe('lab@example.org');
  });

  it('is not there in an account made with Codex alone, which is set up without it', async () => {
    const proxy = (await account(ids.personal)).instance.proxyId;
    const created = connection.client.call('instance.create', {
      name: 'Studio',
      proxyId: proxy as string,
      hasClaude: false,
      hasCodex: true,
    });
    const { instance } = await settled(created);
    expect(instance).toMatchObject({ hasClaude: false, hasCodex: true });
    const steps = stepsOf(instance.id);
    const stages: string[] = [];
    connection.client.subscribe((event) => {
      if (event.event !== 'instance.status' || event.data.instance !== instance.id) return;
      const { setup, codex } = event.data.status;
      const stage = `${setup?.kind}, Codex ${codex?.setup.kind}`;
      if (stages.at(-1) !== stage) stages.push(stage);
    });
    await settled(connection.client.call('instance.start', { instance: instance.id, wait: true }));
    expect(steps()).toEqual(['pending', 'system', 'packages', 'done']);
    // Codex has its turn once the rest of its Linux is there.
    expect(stages.filter((stage) => !stage.startsWith('undefined'))).toEqual([
      'pending, Codex waiting',
      'running, Codex waiting',
      'done, Codex waiting',
      'done, Codex installing',
      'done, Codex ready',
    ]);
    const { status } = await account(instance.id);
    expect(status.claudeCode).toBeUndefined();
    expect(status.codex).toMatchObject({ setup: { kind: 'ready' } });
  });
});
