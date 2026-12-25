// Whose agent an account's face says it is, beside the others it stands with.
import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { TeamMemberRef } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { markIn } from '../crewTestKit';
import { workerKey } from '../model/workers';
import { FacesTogether, WorkerFace } from './WorkerFace';

const CLAUDE: TeamMemberRef = { account: ids.work };
const CODEX: TeamMemberRef = { codex: ids.personal };
/** This computer's own Codex. */
const OWN: TeamMemberRef = { agent: 'a1cx' };
/** What a newer daemon may name. */
const LATER = { later: ids.work } as unknown as TeamMemberRef;

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
});

async function show(workers: readonly TeamMemberRef[], isTogether = true) {
  const faces = workers.map((worker) => (
    <li key={workerKey(worker)}>
      <WorkerFace worker={worker} name="Work" dot="working" />
    </li>
  ));
  const them = workers.map((worker) => ({ worker }));
  const view = renderWithProviders(
    <ul>{isTogether ? <FacesTogether workers={them}>{faces}</FacesTogether> : faces}</ul>,
  );
  dispose = view.unmount;
  return screen.findAllByRole('listitem');
}

describe('the face of who does a card', () => {
  it('says whose agent it is where they are of several, Claude’s as well as Codex’s', async () => {
    const faces = await show([CLAUDE, CODEX, OWN, LATER]);
    // Neither a program on this computer nor one this version does not know has one to say.
    expect(faces.map(markIn)).toEqual(['claude', 'codex', null, null]);
  });

  it('is one account’s with either, told apart by that alone', async () => {
    const faces = await show([CLAUDE, { codex: ids.work }]);
    expect(faces.map(markIn)).toEqual(['claude', 'codex']);
  });

  it.each<[string, TeamMemberRef[]]>([
    ['Claude', [CLAUDE, { account: ids.personal }]],
    ['Codex', [CODEX, { codex: ids.work }]],
    ['Claude beside this computer’s own Codex', [CLAUDE, OWN]],
  ])('says nothing where all are %s', async (_, workers) => {
    expect((await show(workers)).map(markIn)).toEqual([null, null]);
  });

  it('says nothing where nobody says whom it stands with', async () => {
    expect((await show([CLAUDE, CODEX], false)).map(markIn)).toEqual([null, null]);
  });

  it('is decoration all the same, and keeps how it stands', async () => {
    for (const item of await show([CLAUDE, CODEX])) {
      expect(item.firstElementChild).toHaveAttribute('aria-hidden', 'true');
      expect(item.querySelector('[data-dot="working"]')).not.toBeNull();
    }
  });
});
