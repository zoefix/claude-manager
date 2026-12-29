import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { attachSshTerminal, attachTerminal } from './terminal';

const host = vi.hoisted(() => ({
  terminalOpen: vi.fn(),
  sshTerminalOpen: vi.fn(),
  terminalClose: vi.fn(),
  terminalWrite: vi.fn(),
  terminalResize: vi.fn(),
  terminalAck: vi.fn(),
  terminalImage: vi.fn(),
  terminalClipboardImage: vi.fn(),
}));
vi.mock('./shell', () => ({
  shell: host,
  isBytes: () => false,
  toBytes: (value: ArrayBuffer | number[]) =>
    Array.isArray(value) ? Uint8Array.from(value) : new Uint8Array(value),
}));
vi.mock('@tauri-apps/api/core', () => ({ Channel: class {} }));

const params = {
  instance: 'account-a',
  program: { claude: { args: [] } },
  cwd: '/project',
  tty: { cols: 80, rows: 24, term: 'xterm-256color' },
  env: { colorterm: null, termProgram: null, termProgramVersion: null },
  origin: '',
  clipboard: true,
};

beforeEach(() => {
  vi.resetAllMocks();
  host.terminalOpen.mockResolvedValue(17);
  host.sshTerminalOpen.mockResolvedValue(23);
  host.terminalClose.mockResolvedValue(undefined);
  host.terminalWrite.mockResolvedValue(undefined);
  host.terminalResize.mockResolvedValue(undefined);
  host.terminalImage.mockResolvedValue(undefined);
  host.terminalClipboardImage.mockResolvedValue(new Uint8Array([1]).buffer);
});
afterEach(() => vi.restoreAllMocks());

it('preserves typing and image order on the original terminal handle', async () => {
  let finish!: () => void;
  host.terminalImage.mockReturnValue(
    new Promise<void>((resolve) => {
      finish = resolve;
    }),
  );
  const terminal = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
  terminal.write('before');
  const pasted = terminal.pasteImage(new Uint8Array([1, 2, 3]));
  terminal.write('after');
  await vi.waitFor(() =>
    expect(host.terminalImage).toHaveBeenCalledWith(17, new Uint8Array([1, 2, 3])),
  );
  expect(host.terminalWrite).toHaveBeenCalledTimes(1);
  finish();
  await pasted;
  await vi.waitFor(() => expect(host.terminalWrite).toHaveBeenCalledTimes(2));
  expect(
    host.terminalWrite.mock.calls.map((call) => [call[0], new TextDecoder().decode(call[1])]),
  ).toEqual([
    [17, 'before'],
    [17, 'after'],
  ]);
  terminal.close();
});

it('does not terminate typing after an image is rejected', async () => {
  host.terminalImage.mockRejectedValue({ code: 'invalid_request' });
  const events = vi.fn();
  const terminal = attachTerminal(params, { onEvent: events, onData: vi.fn() });
  const pasted = terminal.pasteImage(new Uint8Array([1]));
  terminal.write('still typing');
  await expect(pasted).rejects.toEqual({ code: 'invalid_request' });
  await vi.waitFor(() => expect(host.terminalWrite).toHaveBeenCalledTimes(1));
  expect(events).not.toHaveBeenCalled();
  terminal.close();
});

it('rechecks focus at the actual queue send before invoking the native image command', async () => {
  let finish!: () => void;
  host.terminalWrite.mockReturnValue(
    new Promise<void>((resolve) => {
      finish = resolve;
    }),
  );
  const terminal = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
  terminal.write('before');
  let current = true;
  const pasted = terminal.pasteImage(new Uint8Array([1]), () => current);
  await vi.waitFor(() => expect(host.terminalWrite).toHaveBeenCalledTimes(1));
  current = false;
  finish();
  await pasted;
  expect(host.terminalImage).not.toHaveBeenCalled();
  terminal.close();
});

it('returns a captured PNG without sending it into any terminal', async () => {
  const terminal = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
  await Promise.resolve();
  expect(await terminal.captureClipboardImage()).toEqual(new Uint8Array([1]));
  expect(host.terminalImage).not.toHaveBeenCalled();
  expect(host.terminalWrite).not.toHaveBeenCalled();
  terminal.close();
});

it('bounds pending image bytes and cancels a queued image on close', async () => {
  host.terminalOpen.mockReturnValue(new Promise(() => {}));
  const terminal = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
  await expect(terminal.pasteImage(new Uint8Array(8 * 1024 * 1024 + 1))).rejects.toMatchObject({
    code: 'invalid_request',
  });
  const first = terminal.pasteImage(new Uint8Array([1]));
  await expect(terminal.pasteImage(new Uint8Array([2]))).rejects.toMatchObject({
    code: 'invalid_request',
  });
  terminal.close();
  await expect(first).rejects.toMatchObject({ code: 'cancelled' });
  expect(host.terminalImage).not.toHaveBeenCalled();
});

it('keeps clipboard reads on the original handle and reports an empty clipboard', async () => {
  host.terminalClipboardImage.mockResolvedValue(new ArrayBuffer(0));
  const terminal = attachTerminal(params, { onEvent: vi.fn(), onData: vi.fn() });
  await vi.waitFor(() => expect(host.terminalOpen).toHaveBeenCalled());
  await Promise.resolve();
  expect(await terminal.captureClipboardImage()).toBe(null);
  expect(host.terminalClipboardImage).toHaveBeenCalledWith(17);
  terminal.close();
});

it('opens an SSH shell with its own command, then uses the account terminal’s commands', async () => {
  const terminal = attachSshTerminal(
    { server: 'ssh-1', tty: { cols: 100, rows: 30 } },
    { onEvent: vi.fn(), onData: vi.fn() },
  );
  expect(host.sshTerminalOpen).toHaveBeenCalledWith(
    { server: 'ssh-1', tty: { cols: 100, rows: 30 } },
    expect.anything(),
  );
  expect(host.terminalOpen).not.toHaveBeenCalled();
  terminal.write('ls\r');
  terminal.resize(120, 40);
  await vi.waitFor(() => expect(host.terminalResize).toHaveBeenCalledWith(23, 120, 40));
  expect(new TextDecoder().decode(host.terminalWrite.mock.calls[0]?.[1])).toBe('ls\r');
  await expect(terminal.pasteImage(new Uint8Array([1]))).rejects.toMatchObject({
    code: 'invalid_request',
  });
  await expect(terminal.captureClipboardImage()).rejects.toMatchObject({
    code: 'invalid_request',
  });
  terminal.close();
  expect(host.terminalClose).toHaveBeenCalledWith(23);
});
