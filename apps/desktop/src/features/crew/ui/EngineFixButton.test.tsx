// The one thing to do before a member can work is its own agent's: the other of the same account
// may need something else, or nothing.
import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { MockCodexCase } from '@/ipc/mock/codex/cases';
import type { MockEngineCase } from '@/ipc/mock/engines';
import type { TeamMemberRef } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { workerKey } from '../model/workers';
import { EngineFixButton } from './EngineFixButton';

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

/** Personal's Claude and Codex, a program on this computer, and what a newer daemon may name. */
const WORKERS: readonly TeamMemberRef[] = [
  { account: ids.personal },
  { codex: ids.personal },
  { agent: 'a1cx' },
  { later: ids.personal } as unknown as TeamMemberRef,
];
const NOTHING = '沒有要做的';

function open(claude: MockEngineCase, codex: MockCodexCase) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.engines(2, claude);
  connection.scenarios.codex.play(2, codex);
  const onDone = vi.fn();
  const view = renderWithProviders(
    <ul>
      {WORKERS.map((worker) => (
        <li key={workerKey(worker)}>
          <EngineFixButton worker={worker} engine="cli" onDone={onDone} fallback={NOTHING} />
        </li>
      ))}
    </ul>,
    { connection },
  );
  dispose = view.unmount;
  return { ...view, onDone };
}

const said = () => screen.getAllByRole('listitem').map((row) => row.textContent);

describe('what to do before a member can work', () => {
  it.each<[string, MockEngineCase, MockCodexCase, string[]]>([
    ['both are signed in', 'cliOnly', 'signedIn', [NOTHING, NOTHING, '', '']],
    ['Claude’s sign-in ended', 'cliEnded', 'signedIn', ['登入 CLI', NOTHING, '', '']],
    ['Codex’s sign-in ended', 'cliOnly', 'ended', [NOTHING, '登入 Codex', '', '']],
    ['nobody signed in to Codex yet', 'cliOnly', 'signedOut', [NOTHING, '登入 Codex', '', '']],
    ['Codex came without its sign-in', 'cliOnly', 'leftBehind', [NOTHING, '登入 Codex', '', '']],
    ['neither is signed in', 'cliEnded', 'ended', ['登入 CLI', '登入 Codex', '', '']],
  ])('is each agent’s own where %s', async (_, claude, codex, words) => {
    open(claude, codex);
    await waitFor(() => expect(said()).toEqual(words));
  });

  it('is done for its Codex once that is signed in', async () => {
    const { user, onDone } = open('cliOnly', 'ended');
    await user.click(await screen.findByRole('button', { name: '登入 Codex' }));
    expect(await screen.findByRole('dialog', { name: '登入 Personal 的 Codex' })).toBeVisible();
    await waitFor(() => expect(onDone).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(said()).toEqual([NOTHING, NOTHING, '', '']));
  });
});
