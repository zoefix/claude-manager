import { screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { FindRevealContext } from '../find/findReveal';
import { ToolGroup } from '../ToolGroup';
import type { ToolEntry } from './stretches';

function tool(
  id: string,
  name: string,
  input: unknown,
  overrides: Partial<ToolItem> = {},
): ToolItem {
  return { kind: 'tool', id, tool: name, input, state: 'done', output: '', ...overrides };
}

const START = Date.UTC(2026, 2, 2, 10);

/** A command that took two seconds, `at` seconds in. */
const bash = (id: string, command: string, at: number, overrides: Partial<ToolItem> = {}) =>
  tool(
    id,
    'Bash',
    { command },
    { startedAt: START + at * 1000, endedAt: START + (at + 2) * 1000, ...overrides },
  );

const TRIES = [
  bash('a', 'pnpm vitest run a.test.ts', 0, { output: 'Tests  3 passed (3)' }),
  bash('b', 'pnpm vitest run b.test.ts', 4, {
    state: 'error',
    output: 'AssertionError: expected 1 to be 2',
  }),
  bash('c', 'pnpm vitest run b.test.ts', 8, { output: 'Tests  5 passed (5)' }),
];
const LINE = /^執行了 pnpm vitest/;

const run = (entries: readonly ToolEntry[], isLive = false) => (
  <ToolGroup
    entries={entries}
    tools={entries.filter((entry) => entry.kind === 'tool')}
    isLive={isLive}
  />
);

/** A turn under way: its calls, and what they are once the button is pressed. */
function Going({ first, then }: { first: readonly ToolItem[]; then: readonly ToolItem[] }) {
  const [shown, setShown] = useState(first);
  return (
    <>
      <button type="button" onClick={() => setShown(then)}>
        go on
      </button>
      {run(shown, true)}
    </>
  );
}

afterEach(() => vi.restoreAllMocks());

describe('a command turned away before it ran', () => {
  const WHY = "Claude Manager runs builds on the user's Mac.";
  /** As Codex tells of one: only why, and of ours the command comes first. */
  const heldBack = (id: string, command: string) =>
    tool(id, 'Bash', undefined, { state: 'stopped', output: `${command}\n${WHY}` });

  it('says so and which one, and why under it', async () => {
    const { user } = renderWithProviders(run([heldBack('a', 'cargo test --workspace')]));
    const line = await screen.findByRole('button', { name: '擋下了指令' });
    expect(line).toHaveAccessibleDescription('cargo test --workspace');
    expect(screen.queryByText(WHY, { exact: false })).not.toBeInTheDocument();
    await user.click(line);
    expect(screen.getByText(WHY, { exact: false })).toBeInTheDocument();
  });

  it('shares its line with the next one, and none with a command that ran', async () => {
    const calls = [heldBack('a', 'cargo test'), heldBack('b', 'make -j8'), bash('c', 'date', 0)];
    const { user } = renderWithProviders(run(calls));
    const line = await screen.findByRole('button', { name: /^擋下了指令\s*2 次$/ });
    expect(line).toHaveAccessibleDescription('make -j8');
    await user.click(line);
    for (const name of [/cargo test$/, /make -j8$/]) {
      expect(screen.getByRole('button', { name })).toBeInTheDocument();
    }
  });
});

describe('calls of a kind in one line', () => {
  it('says what was done, what came of it, how often, how long, and that one failed', async () => {
    renderWithProviders(run(TRIES));
    const line = await screen.findByRole('button', { name: LINE });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(line).toHaveAccessibleName(/^執行了 pnpm vitest\s*1 次失敗\s*3 次\s*6s\s*成功$/);
    expect(line).toHaveAccessibleDescription('Tests 5 passed (5)');
  });

  it('tells a pointer that rests on it the whole of what is cut short, and nothing else', async () => {
    const width = vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(300);
    vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockReturnValue(300);
    const { user } = renderWithProviders(run(TRIES));
    const line = await screen.findByRole('button', { name: LINE });
    await user.hover(line);
    expect(line).not.toHaveAttribute('title');
    await user.unhover(line);
    width.mockReturnValue(80);
    await user.hover(line);
    expect(line).toHaveAttribute('title', '執行了 pnpm vitest\nTests 5 passed (5)');
    await user.unhover(line);
    expect(line).not.toHaveAttribute('title');
  });

  it('tells a pointer a whole command of which the line says only the work', async () => {
    const command = 'export PATH="/opt/bin:$PATH"; cd /w/app && pnpm build';
    const { user } = renderWithProviders(run([bash('x', command, 0)]));
    const line = await screen.findByRole('button', { name: /^執行了 pnpm build/ });
    await user.hover(line);
    expect(line).toHaveAttribute('title', command);
    // Under it stands the whole, and find looks for its words there.
    await user.click(line);
    expect(screen.getByText(command)).toBeInTheDocument();
    expect(within(line).getByText('執行了 pnpm build')).toHaveAttribute('data-find-skip');
  });

  it('leads from the count of failures to the call that failed', async () => {
    const { user } = renderWithProviders(run(TRIES));
    const count = await screen.findByRole('button', { name: '1 次失敗' });
    // The conversation stays where a press opened something, and knows by this that it did.
    expect(count).toHaveAttribute('aria-expanded', 'false');
    await user.click(count);
    expect(count).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('AssertionError: expected 1 to be 2');
    const failed = screen.getByRole('button', { name: /^2\s*b\.test\.ts.*失敗$/ });
    expect(failed).toHaveAttribute('aria-expanded', 'true');
    expect(failed).toHaveFocus();
  });

  it('says that one on the way was stopped, and of the last one only once', async () => {
    const [first, second, last] = TRIES as [ToolItem, ToolItem, ToolItem];
    const stopped = { ...second, state: 'stopped', output: '' } as const;
    const { unmount } = renderWithProviders(run([first, stopped, last]));
    const line = await screen.findByRole('button', { name: LINE });
    expect(line).toHaveAccessibleName(/^執行了 pnpm vitest\s*1 次已停止\s*3 次\s*6s\s*成功$/);
    // It leads nowhere, so it is no button.
    expect(screen.getAllByRole('button')).toEqual([line]);
    unmount();
    renderWithProviders(run([first, last, stopped]));
    expect(await screen.findByRole('button', { name: LINE })).toHaveAccessibleName(
      /^執行了 pnpm vitest\s*3 次\s*6s\s*已停止$/,
    );
  });

  it('says so when every one of them failed', async () => {
    renderWithProviders(run(TRIES.map((each) => ({ ...each, state: 'error' as const }))));
    expect(await screen.findByRole('button', { name: LINE })).toHaveAccessibleName(
      /^執行了 pnpm vitest\s*3 次都失敗\s*6s\s*失敗$/,
    );
  });

  it('opens to its calls, by what sets them apart, and each to its output', async () => {
    const { user } = renderWithProviders(run(TRIES));
    await user.click(await screen.findByRole('button', { name: LINE }));
    const first = screen.getByRole('button', { name: /^1\s*a\.test\.ts/ });
    expect(screen.queryByText(/3 passed/)).toBeNull();
    await user.click(first);
    expect(screen.getByText(/3 passed/)).toBeInTheDocument();
    // The line and its call each tell a part of the command: the whole of it is here.
    expect(screen.getByText('pnpm vitest run a.test.ts')).toBeInTheDocument();
  });

  it('counts up without other words, in the same place, while more of the same comes', async () => {
    const next = bash('d', 'pnpm vitest run c.test.ts', 12, {
      state: 'running',
      endedAt: undefined,
    });
    const { user } = renderWithProviders(<Going first={TRIES} then={[...TRIES, next]} />);
    const line = await screen.findByRole('button', { name: LINE });
    await user.click(screen.getByRole('button', { name: 'go on' }));
    expect(line).toBeInTheDocument();
    expect(line).toHaveAccessibleName(/^執行中\s*執行了 pnpm vitest\s*1 次失敗\s*4 次/);
    expect(line).toHaveAccessibleDescription('c.test.ts');
  });

  it('keeps the output that is being read open as more of the same comes', async () => {
    const { user } = renderWithProviders(<Going first={TRIES.slice(0, 1)} then={TRIES} />);
    await user.click(await screen.findByRole('button', { name: LINE }));
    expect(screen.getByText(/3 passed/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'go on' }));
    expect(screen.getByRole('button', { name: LINE })).toHaveAccessibleName(/3 次/);
    expect(screen.getByText(/3 passed/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^3\s*b\.test\.ts/ })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
  });

  it('goes on for a moment after a call, as the next one mostly follows at once', async () => {
    const running = TRIES.map((each) => ({ ...each, state: 'running' as const }));
    const { user } = renderWithProviders(<Going first={running} then={TRIES} />);
    const line = await screen.findByRole('button', { name: /^執行中\s*執行了 pnpm vitest/ });
    await user.click(screen.getByRole('button', { name: 'go on' }));
    expect(line).toHaveAccessibleName(/^執行中.*3 次/);
    await waitFor(() => expect(line).toHaveAccessibleName(/^執行了.*成功$/), { timeout: 3000 });
  });

  it('never folds a deletion in, and says what it deletes', async () => {
    const clean = tool('x', 'Bash', { command: 'rm -rf dist', description: 'Clean up' });
    renderWithProviders(run([...TRIES, clean]));
    expect(await screen.findByRole('button', { name: /^Clean up/ })).toHaveAccessibleDescription(
      'rm -rf dist',
    );
  });

  it('opens down to a call a find jumped into', async () => {
    renderWithProviders(
      <FindRevealContext.Provider value={{ itemId: 'a', serial: 1 } as never}>
        {run(TRIES)}
      </FindRevealContext.Provider>,
    );
    expect(await screen.findByText(/3 passed/)).toBeInTheDocument();
  });

  it('keeps thinking between two calls among them', async () => {
    const thinking = { kind: 'thinking', id: 't', text: 'why', startedAt: 0, endedAt: 1 } as const;
    const [first, second] = TRIES as [ToolItem, ToolItem];
    const { user } = renderWithProviders(run([first, thinking, second]));
    expect(screen.queryByText('why')).toBeNull();
    await user.click(await screen.findByRole('button', { name: LINE }));
    expect(document.querySelector('[data-item-id="t"]')).toBeInTheDocument();
  });

  it('draws the last calls of a very long line, and the ones before when asked', async () => {
    // Thinking between them is no call: it neither counts nor takes the place of one.
    const many = Array.from({ length: 40 }, (_, at): ToolEntry[] => [
      bash(`m${at}`, `pnpm vitest run ${at}.test.ts`, at),
      { kind: 'thinking', id: `t${at}`, text: 'why', startedAt: 0, endedAt: 1 },
    ]).flat();
    const { user } = renderWithProviders(run(many));
    await user.click(await screen.findByRole('button', { name: LINE }));
    expect(screen.queryByText('9.test.ts')).toBeNull();
    expect(screen.getByText('10.test.ts')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '前面還有 10 次' }));
    expect(screen.getByText('0.test.ts')).toBeInTheDocument();
  });

  it('keeps the call that is being read where it is as a very long line grows', async () => {
    const many = Array.from({ length: 45 }, (_, at) =>
      bash(`m${at}`, `pnpm vitest run ${at}.test.ts`, at, { output: `Tests  ${at} passed` }),
    );
    const { user } = renderWithProviders(<Going first={many.slice(0, 40)} then={many} />);
    await user.click(await screen.findByRole('button', { name: LINE }));
    const read = screen.getByRole('button', { name: /^11\s*10\.test\.ts/ });
    await user.click(read);
    await user.click(screen.getByRole('button', { name: 'go on' }));
    expect(screen.getByRole('button', { name: LINE })).toHaveAccessibleName(/45 次/);
    expect(read).toBeInTheDocument();
    expect(screen.getByText('Tests 10 passed')).toBeInTheDocument();
    expect(screen.getByText('44.test.ts')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '前面還有 10 次' })).toBeInTheDocument();
  });
});

describe('a background command under way', () => {
  const start = tool(
    's',
    'mcp__host__job_start',
    { command: 'pnpm build' },
    { output: 'started job j1 (pid 1)', startedAt: Date.now() - 5000, endedAt: Date.now() - 4900 },
  );
  const look = (id: string, state: string, said: string) =>
    tool(id, 'mcp__host__job_read', { job: 'j1' }, { output: `job j1: ${state}\n${said}` });
  const going = [start, look('r', 'running', 'Building 12/40')];

  it('goes on between two looks at it, and only while the turn does', async () => {
    const { unmount } = renderWithProviders(run(going, true));
    const line = await screen.findByRole('button', { name: /^執行中\s*正在電腦上執行 pnpm build/ });
    expect(line).toHaveAccessibleDescription('Building 12/40');
    unmount();
    renderWithProviders(run(going));
    expect(
      await screen.findByRole('button', { name: /^在電腦上開始執行 pnpm build/ }),
    ).toBeVisible();
    expect(screen.queryByText('成功')).toBeNull();
  });

  it('is named where it is told to stop', async () => {
    const signal = { job: 'j1', signal: 'terminate' };
    renderWithProviders(run([start, tool('k', 'mcp__host__job_signal', signal)]));
    expect(await screen.findByRole('button', { name: /^叫停了 pnpm build\s*成功$/ })).toBeVisible();
  });

  it.each(['pnpm install', 'git push'])(
    'stands as begun, not as done, when the CLI moved %s there',
    async (command) => {
      const output =
        'MCP tool "host/run" is still running after 120s. It was moved to the background as task k1.';
      const times = { startedAt: START, endedAt: START + 120_000 };
      const moved = tool('m', 'mcp__host__run', { command }, { output, ...times });
      const { unmount } = renderWithProviders(run([moved]));
      // Nor does it say how long it took: so long it was only waited for.
      const name = new RegExp(`^在電腦上開始執行 ${command}$`);
      expect(await screen.findByRole('button', { name })).toBeVisible();
      unmount();
      renderWithProviders(run([{ ...moved, output: 'exit code 0 · 120 s' }]));
      const done = new RegExp(`^在電腦上執行了 ${command}\\s*2m 0s\\s*成功$`);
      expect(await screen.findByRole('button', { name: done })).toBeVisible();
    },
  );

  it.each(['pnpm install', 'git push'])(
    'says no more than that %s began, however long it waited for its turn',
    async (command) => {
      const output = 'started job j1 (pid 1)';
      const times = { startedAt: START, endedAt: START + 120_000 };
      const begun = { output, isBack: true, ...times } as const;
      renderWithProviders(run([tool('j', 'mcp__host__job_start', { command }, begun)]));
      const name = new RegExp(`^在電腦上開始執行 ${command}$`);
      expect(await screen.findByRole('button', { name })).toBeVisible();
    },
  );

  it('is over, neither done nor failed, where nobody says how it left', async () => {
    const instead =
      'Error: result (48,038 characters across 1,511 lines) exceeds maximum allowed tokens. Output has been saved to /home/me/a.txt.\n- If you cannot read the file (file not found), STOP retrying.';
    const over = tool('m', 'mcp__host__run', { command: 'pnpm build' }, { output: instead });
    const moved = 'MCP tool "host/run" was moved to the background as task k1.';
    const name = /^在電腦上執行了 pnpm build\s*已結束$/;
    for (const item of [
      over,
      { ...over, isBack: true } as const,
      { ...over, output: moved, isBack: true } as const,
    ]) {
      const { unmount } = renderWithProviders(run([item]));
      expect(await screen.findByRole('button', { name })).toBeVisible();
      expect(screen.queryByText(/STOP retrying|moved to the background/)).toBeNull();
      unmount();
    }
    // The same of one that has a line of its own, and of each in an open line.
    const push = { ...over, id: 'p', input: { command: 'git push' } };
    const { unmount } = renderWithProviders(run([push]));
    expect(
      await screen.findByRole('button', { name: /^在電腦上執行了 git push\s*已結束$/ }),
    ).toBeVisible();
    unmount();
    const { user } = renderWithProviders(run([over, { ...over, id: 'n' }]));
    await user.click(await screen.findByRole('button', { name: /^在電腦上執行了 pnpm build/ }));
    expect(screen.getAllByText('已結束')).toHaveLength(3);
    expect(screen.queryByText('成功')).toBeNull();
  });

  it('is told of as failed once, by how it ended and its last words', async () => {
    const ended = look('e', 'exited with code 2', 'error: no such file');
    renderWithProviders(run([...going, ended, { ...ended, id: 'f' }]));
    const line = await screen.findByRole('button', { name: /^在電腦上執行了 pnpm build.*失敗$/ });
    expect(line).toHaveAccessibleDescription('error: no such file');
    expect(within(line).queryByText(/次失敗/)).toBeNull();
    expect(screen.queryByRole('button', { name: /次失敗$/ })).toBeNull();
  });
});
