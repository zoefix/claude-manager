import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName, ParamsOf, ResultOf } from '../methods';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** Asks the mock daemon and lets the simulated delays pass. */
async function call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
  const asked = connection.client.call(method, params);
  await vi.advanceTimersByTimeAsync(3000);
  return asked;
}

const CLAUDE = { exitIp: '203.0.113.41', country: 'SG', isSplit: true, othersIp: '198.51.100.77' };
const OTHERS = { exitIp: '198.51.100.77', country: 'JP' };
const id = ids.singapore;

/** Every account that goes through it goes on with Codex alone. */
async function takeClaudeOut() {
  const views = await call('instance.list', null);
  const there = views.filter(({ instance }) => instance.proxyId === id);
  expect(there).not.toHaveLength(0);
  for (const { instance } of there) connection.scenarios.codex.takeClaudeOut(instance.slot);
}

describe('whom a proxy is tested for, in the mock daemon', () => {
  it('is the accounts there until somebody picks', async () => {
    expect(await call('proxy.test', { id })).toMatchObject(CLAUDE);
    expect(await call('proxy.recheck', { id })).toMatchObject(CLAUDE);
    const forCodex = await call('proxy.recheck', { id, providers: ['codex'] });
    expect(forCodex).toMatchObject(OTHERS);
    expect(forCodex).not.toHaveProperty('isSplit');

    await takeClaudeOut();
    expect(await call('proxy.test', { id })).toMatchObject(OTHERS);
    const forBoth = await call('proxy.recheck', { id, providers: ['claude', 'codex'] });
    expect(forBoth).toMatchObject(CLAUDE);
  });

  it('is everybody while its settings are not saved, until somebody picks', async () => {
    const typed = { host: 'sg.example.net', port: 443, credentials: null };
    expect(await call('proxy.testDraft', typed)).toMatchObject(CLAUDE);
    expect(await call('proxy.testDraft', { ...typed, providers: ['codex'] })).toMatchObject(OTHERS);
    const stored = { host: '', port: 0, credentials: null, saved: id };
    expect(await call('proxy.testDraft', stored)).toMatchObject(CLAUDE);
    expect(await call('proxy.testDraft', { ...stored, providers: ['codex'] })).toMatchObject(
      OTHERS,
    );
    await takeClaudeOut();
    expect(await call('proxy.testDraft', stored)).toMatchObject(OTHERS);
    expect(await call('proxy.testDraft', typed)).toMatchObject(CLAUDE);
  });
});
