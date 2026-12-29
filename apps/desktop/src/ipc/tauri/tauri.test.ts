import type { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '../errors';
import type { AttachParams } from '../types';
import { createTauriDaemon } from './daemon';
import { tailLogs } from './logs';
import { attachChatHost, attachTerminal } from './terminal';

interface TauriInternals {
  runCallback(id: number, data: unknown): void;
}

/** Delivers a message the way the shell does: through the Channel's callback, in order. */
function send(channel: Channel<unknown>, index: number, message: unknown): void {
  (window as unknown as { __TAURI_INTERNALS__: TauriInternals }).__TAURI_INTERNALS__.runCallback(
    channel.id,
    { index, message },
  );
}

class Deferred<T> {
  resolve: (value: T) => void = () => {};
  readonly promise = new Promise<T>((resolve) => {
    this.resolve = resolve;
  });
}

/** Lets pending promise callbacks run. */
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const params: AttachParams = {
  instance: 'claude1',
  program: { shell: { argv: null } },
  cwd: '/Users/me/Developer/app',
  tty: { cols: 80, rows: 24, term: 'xterm-256color' },
  env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '0.1.0' },
  origin: 'Claude Manager',
  clipboard: true,
};

afterEach(() => clearMocks());

describe('the Tauri terminal', () => {
  it('keeps input in order, merging what piles up while a write is in flight', async () => {
    const decoder = new TextDecoder();
    const calls: string[] = [];
    const opened = new Deferred<number>();
    const firstWrite = new Deferred<void>();
    mockIPC((command, payload) => {
      if (command === 'terminal_open') return opened.promise;
      if (command === 'terminal_write') {
        calls.push(`write ${decoder.decode(payload as Uint8Array)}`);
        return calls.length === 1 ? firstWrite.promise : null;
      }
      if (command === 'terminal_resize') {
        const { cols, rows } = payload as { cols: number; rows: number };
        calls.push(`resize ${cols}x${rows}`);
      }
      return null;
    });

    const session = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
    session.write('ab');
    session.resize(100, 30);
    await settle();
    expect(calls).toEqual([]);

    opened.resolve(7);
    await settle();
    session.write('c');
    session.write(new TextEncoder().encode('d'));
    firstWrite.resolve();
    await settle();
    expect(calls).toEqual(['write ab', 'resize 100x30', 'write cd']);
  });

  it('takes the size back in its place: after the size, before the key typed next', async () => {
    const decoder = new TextDecoder();
    const calls: string[] = [];
    mockIPC((command, payload) => {
      if (command === 'terminal_open') return 4;
      if (command === 'terminal_write')
        calls.push(`write ${decoder.decode(payload as Uint8Array)}`);
      if (command === 'terminal_resize') {
        const { cols, rows } = payload as { cols: number; rows: number };
        calls.push(`resize ${cols}x${rows}`);
      }
      if (command === 'terminal_take_size') calls.push(`takeSize ${JSON.stringify(payload)}`);
      return null;
    });
    const session = attachChatHost(
      { host: 'h1', role: 'terminal' },
      { onEvent: vi.fn(), onData: vi.fn() },
    );
    session.write('a');
    session.resize(120, 40);
    session.takeSize();
    session.write('b');
    await settle();
    expect(calls).toEqual(['write a', 'resize 120x40', 'takeSize {"handle":4}', 'write b']);
  });

  it('passes output and control messages on, and reports a failed start as an error', async () => {
    let channel: Channel<unknown> | null = null;
    mockIPC((command, payload) => {
      if (command === 'terminal_open') {
        channel = (payload as { channel: Channel<unknown> }).channel;
        return 3;
      }
      return null;
    });
    const onEvent = vi.fn();
    const onData = vi.fn();
    attachTerminal(params, { onEvent, onData });
    await settle();
    if (!channel) throw new Error('no channel');
    send(channel, 0, { ready: {} });
    send(channel, 1, new Uint8Array([104, 105]).buffer);
    send(channel, 2, [111, 107]);
    expect(onEvent).toHaveBeenCalledWith({ ready: {} });
    expect(onData).toHaveBeenNthCalledWith(1, new Uint8Array([104, 105]));
    expect(onData).toHaveBeenNthCalledWith(2, new Uint8Array([111, 107]));

    mockIPC(() => {
      throw { code: 'folder_not_shared', message: 'not shared', params: { path: '/x' } };
    });
    const failed = vi.fn();
    attachTerminal(params, { onEvent: failed, onData: vi.fn() });
    await settle();
    expect(failed).toHaveBeenCalledWith({
      error: { code: 'folder_not_shared', message: 'not shared', params: { path: '/x' } },
    });
  });

  it('closes a session that ended before the shell named it', async () => {
    const opened = new Deferred<number>();
    const closed: unknown[] = [];
    mockIPC((command, payload) => {
      if (command === 'terminal_open') return opened.promise;
      if (command === 'terminal_close') closed.push(payload);
      return null;
    });
    const session = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
    session.close();
    opened.resolve(9);
    await settle();
    expect(closed).toEqual([{ handle: 9 }]);
  });
});

describe('the Tauri log tail', () => {
  it('turns chunks into whole lines', async () => {
    let channel: Channel<unknown> | null = null;
    mockIPC((command, payload) => {
      if (command === 'logs_open') {
        channel = (payload as { channel: Channel<unknown> }).channel;
        return 1;
      }
      return null;
    });
    const lines: string[] = [];
    tailLogs({ lines: 10, follow: true }, (line) => lines.push(line));
    await settle();
    if (!channel) throw new Error('no channel');
    const encoder = new TextEncoder();
    send(channel, 0, encoder.encode('first line\nsec').buffer);
    send(channel, 1, encoder.encode('ond line\n').buffer);
    send(channel, 2, encoder.encode('last').buffer);
    send(channel, 3, { exit: { code: 0 } });
    expect(lines).toEqual(['first line', 'second line', 'last']);
  });
});

describe('the Tauri daemon client', () => {
  it('forwards only the protocol methods', async () => {
    const invoked: string[] = [];
    mockIPC((command) => {
      invoked.push(command);
      return command === 'connection_state' ? { state: 'connected' } : [];
    });
    const client = createTauriDaemon();
    const unknown = 'instance.explode' as 'instance.list';
    await expect(client.call(unknown, null)).rejects.toBeInstanceOf(DaemonError);
    expect(invoked).not.toContain('rpc');
    await expect(client.call('instance.list', null)).resolves.toEqual([]);
    expect(invoked).toContain('rpc');
  });

  it('turns failures into daemon errors with their codes', async () => {
    mockIPC((command) => {
      if (command === 'rpc')
        throw { code: 'name_taken', message: 'taken', params: { name: 'Work' } };
      return { state: 'connected' };
    });
    const client = createTauriDaemon();
    const failure = await client
      .call('instance.create', { name: 'Work' })
      .catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(DaemonError);
    expect((failure as DaemonError).apiError.code).toBe('name_taken');
  });

  it('starts a fresh event feed for each first listener', async () => {
    const feeds: Channel<unknown>[] = [];
    mockIPC((command, payload) => {
      if (command === 'events_subscribe')
        feeds.push((payload as { channel: Channel<unknown> }).channel);
      return command === 'connection_state' ? { state: 'connecting' } : null;
    });
    const client = createTauriDaemon();
    const first = vi.fn();
    const stop = client.subscribe(first);
    stop();
    const second = vi.fn();
    client.subscribe(second);
    await settle();
    expect(feeds).toHaveLength(2);
    const [stale, current] = feeds;
    if (!stale || !current) throw new Error('missing feeds');
    send(stale, 0, { event: 'daemon.stopping' });
    send(current, 0, { event: 'daemon.stopping' });
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });
});
