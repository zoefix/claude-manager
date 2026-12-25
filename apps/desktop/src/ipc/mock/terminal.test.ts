import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { SessionInfo } from '../types';
import { APP as CWD } from './chats/tabTestKit';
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

/** Opens a shell, or `argv`; `write` runs at once, or when the session says it is ready. */
function openShell(
  write: (input: (text: string) => void) => void,
  when: 'now' | 'ready',
  argv: string[] | null = null,
) {
  const decoder = new TextDecoder();
  let screen = '';
  let input: (text: string) => void = () => {};
  const session = connection.client.attachTerminal(
    {
      instance: ids.work,
      program: { shell: { argv } },
      cwd: CWD,
      tty: { cols: 100, rows: 30, term: 'xterm-256color' },
      env: { colorterm: null, termProgram: null, termProgramVersion: null },
      origin: 'Claude Manager',
      clipboard: false,
    },
    {
      onEvent: (streamEvent) => {
        if (when === 'ready' && 'ready' in streamEvent) write(input);
      },
      onData: (data) => {
        screen += decoder.decode(data);
      },
    },
  );
  input = (text) => session.write(text);
  if (when === 'now') write(input);
  return () => screen;
}

const typed = (size: number) => 'Q'.repeat(size);

it('keeps what is written before the session runs up to 64 KiB, as the daemon does', async () => {
  const small = openShell((input) => input(typed(60_000)), 'now');
  const large = openShell((input) => input(typed(70_000)), 'now');
  await vi.advanceTimersByTimeAsync(1000);
  expect(small()).toContain(typed(60_000));
  // The daemon drops a write that would go past its limit; none of it arrives.
  expect(large()).not.toContain('Q');
});

it('hands over everything written once the session said it is ready', async () => {
  const large = openShell((input) => input(typed(70_000)), 'ready');
  await vi.advanceTimersByTimeAsync(1000);
  expect(large()).toContain(typed(70_000));
});

it('runs Codex’s own program where it is asked for, and says so of the session', async () => {
  const opened: SessionInfo[] = [];
  const stop = connection.client.subscribe((event) => {
    if (event.event === 'session.opened') opened.push(event.data);
  });
  const shell = openShell(() => {}, 'now');
  const codex = openShell(() => {}, 'now', ['codex', 'resume', 'some-session']);
  await vi.advanceTimersByTimeAsync(1000);
  stop();
  expect(opened.map(({ kind, provider }) => [kind, provider])).toEqual([
    ['shell', undefined],
    ['shell', 'codex'],
  ]);
  expect(shell()).not.toContain('Codex');
  expect(codex()).toContain('OpenAI Codex');
  expect(codex()).toContain('some-session');
});
