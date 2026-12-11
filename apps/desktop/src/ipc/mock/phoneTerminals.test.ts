import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toApiError } from '../errors';
import type { MethodName, ParamsOf, ResultOf } from '../methods';
import type { AttachParams, ChatHost } from '../types';
import { APP as CWD } from './chats/tabTestKit';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection;

const PARAMS: AttachParams = {
  instance: ids.work,
  program: { shell: { argv: null } },
  cwd: CWD,
  tty: { cols: 100, rows: 30, term: 'xterm-256color' },
  env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '1.0.0' },
  origin: 'Claude Manager',
  clipboard: true,
};

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.phoneRemote('connected');
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** `client.call` of the connection the test is on. */
function call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
  return connection.client.call(method, params);
}

const codeAndNeeds = (promise: Promise<unknown>) =>
  promise.then(
    () => null,
    (error: unknown) => {
      const problem = toApiError(error);
      return `${problem.code}/${problem.params?.needs ?? ''}`;
    },
  );

/** A chat host whose terminal runs, as a tab's does. */
async function runningHost(): Promise<ChatHost> {
  const host = await call('chatHost.create', { instance: ids.work, cwd: CWD, record: { v: 1 } });
  connection.client.startHeldTerminal(
    PARAMS,
    { id: host.id, role: 'terminal' },
    { onEvent: () => {}, onData: () => {} },
  );
  await vi.advanceTimersByTimeAsync(100);
  return host;
}

async function phonesAt(host: ChatHost) {
  await vi.advanceTimersByTimeAsync(10);
  const hosts = await call('chatHost.list', {});
  return hosts.find((entry) => entry.id === host.id)?.phoneTerminals ?? [];
}

async function phones() {
  return (await call('remote.status', null)).phones;
}

describe('the mock’s phones at terminals', () => {
  it('lets the phone in use open running terminals, and type there', async () => {
    const host = await runningHost();
    connection.scenarios.phoneAtTerminal('watching');
    const [zoe] = await phones();
    expect(zoe).toMatchObject({ canUseFullAccess: true, canUseTerminal: true });
    expect(await phonesAt(host)).toEqual([{ phone: zoe?.id, name: 'Zoe 的 iPhone' }]);

    const later = await runningHost();
    expect(await phonesAt(later)).toHaveLength(1);

    connection.scenarios.phoneTypes();
    const [typed] = await phonesAt(host);
    expect(typed?.typedAt).toEqual(expect.any(String));
  });

  it('sends the phone away from one terminal, where it stays away', async () => {
    const host = await runningHost();
    const other = await runningHost();
    connection.scenarios.phoneAtTerminal('watching');
    const [zoe] = await phones();
    await call('remote.phoneTerminalEnd', { phone: zoe?.id ?? '', host: host.id });
    expect(await phonesAt(host)).toEqual([]);
    expect(await phonesAt(other)).toHaveLength(1);
    await call('chatHost.update', { host: host.id, record: { v: 2 }, revision: host.revision });
    expect(await phonesAt(host)).toEqual([]);
    expect(
      await codeAndNeeds(call('remote.phoneTerminalEnd', { phone: 'nobody', host: host.id })),
    ).toBe('not_found/');
  });

  it('ends every terminal of a phone whose switch, or full access, goes off', async () => {
    const host = await runningHost();
    connection.scenarios.phoneAtTerminal('watching');
    const [zoe] = await phones();
    await call('remote.phoneSet', { phone: zoe?.id ?? '', canUseFullAccess: false });
    expect(await phonesAt(host)).toEqual([]);
    expect((await phones())[0]).toMatchObject({ canUseFullAccess: false, canUseTerminal: false });
  });

  it('gives a terminal the phone’s size until the window takes it back', async () => {
    const host = await call('chatHost.create', { instance: ids.work, cwd: CWD, record: { v: 1 } });
    const sizes: string[] = [];
    const window = connection.client.startHeldTerminal(
      PARAMS,
      { id: host.id, role: 'terminal' },
      {
        onEvent: (event) => {
          if ('resize' in event) sizes.push(`${event.resize.cols}x${event.resize.rows}`);
        },
        onData: () => {},
      },
    );
    await vi.advanceTimersByTimeAsync(100);
    const fitOf = async () => {
      await vi.advanceTimersByTimeAsync(10);
      const hosts = await call('chatHost.list', {});
      return hosts.find((entry) => entry.id === host.id)?.terminalFit;
    };
    connection.scenarios.phoneAtTerminal('fit');
    const [zoe] = await phones();
    expect(await fitOf()).toEqual({ phone: zoe?.id, cols: 46, rows: 32 });
    // The window's own size waits while the phone has the terminal's.
    window.resize(120, 40);
    expect(await fitOf()).toEqual({ phone: zoe?.id, cols: 46, rows: 32 });
    window.takeSize();
    expect(await fitOf()).toBeUndefined();
    expect(sizes).toEqual(['46x32', '120x40']);
  });

  it('turns the terminal on only over full access, for an app that asked for it', async () => {
    const [zoe, android] = await phones();
    expect(
      await codeAndNeeds(call('remote.phoneSet', { phone: zoe?.id ?? '', canUseTerminal: true })),
    ).toBe('invalid_request/canUseFullAccess');
    await call('remote.phoneSet', { phone: android?.id ?? '', canUseFullAccess: true });
    expect(
      await codeAndNeeds(
        call('remote.phoneSet', { phone: android?.id ?? '', canUseTerminal: true }),
      ),
    ).toBe('invalid_request/terminalApp');
    const both = await call('remote.phoneSet', {
      phone: zoe?.id ?? '',
      canUseFullAccess: true,
      canUseTerminal: true,
    });
    expect(both).toMatchObject({ canUseFullAccess: true, canUseTerminal: true });
  });
});
