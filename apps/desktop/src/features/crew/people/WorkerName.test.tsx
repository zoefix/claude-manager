// What stays of a worker's name where there is no room for all of it.
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TeamMemberRef } from '@/ipc/types';
import { WorkerName } from './WorkerName';

/** The name as it reads, and the part of it that may be cut. */
function show(worker: TeamMemberRef, name: string, before?: string) {
  const { container } = render(<WorkerName worker={worker} name={name} before={before} />);
  const parts = [...container.querySelectorAll('[data-fits]')].map((part) => part.textContent);
  return [container.textContent, ...parts];
}

describe('the name of who does a card', () => {
  it.each<[string, TeamMemberRef, string, string]>([
    ['an account’s Claude beside its Codex', { account: 'a1' }, 'Work · Claude', 'Work'],
    ['its Codex', { codex: 'a1' }, 'Work · Codex', 'Work'],
    ['an account with one agent', { account: 'a1' }, 'Work', 'Work'],
    ['a program on this computer', { agent: 'c1' }, 'My · Codex', 'My · Codex'],
  ])('is cut in the account’s part alone: %s', (_, worker, name, cut) => {
    expect(show(worker, name)).toEqual([name, cut]);
    // What stands before it gives way with the account.
    expect(show(worker, name, 'Tests')).toEqual([`Tests · ${name}`, `Tests · ${cut}`]);
  });

  it('is read out with a space before whose agent it is', () => {
    render(
      <button type="button">
        <WorkerName worker={{ codex: 'a1' }} name="Work · Codex" before="Tests" />
      </button>,
    );
    expect(screen.getByRole('button', { name: 'Tests · Work · Codex' })).toBeInTheDocument();
  });

  it('leaves no mark behind where nobody knows it any more', () => {
    expect(show({ codex: 'a1' }, '', 'Tests')).toEqual(['Tests', 'Tests']);
  });
});
