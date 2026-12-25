import { expect, it } from 'vitest';
import type { CrewMember } from '@/ipc/types';
import { patched } from './memberPatch';

const lead = {
  id: 'm1',
  name: '駕駛員',
  worker: { account: 'x' },
  workerName: 'Work',
  isLead: true,
  engine: 'desktop',
  seats: 1,
} as CrewMember;

it('keeps a lead with either of an account’s two, a choice of sign-in with its Claude alone', () => {
  const claude = patched(lead, { worker: { account: 'y' } });
  expect(claude).toMatchObject({ isLead: true, engine: 'desktop' });
  const codex = patched(lead, { worker: { codex: 'x' } });
  expect(codex.isLead).toBe(true);
  expect(codex).not.toHaveProperty('engine');
  const agent = patched(lead, { worker: { agent: 'a1' } });
  expect(agent).not.toHaveProperty('isLead');
  expect(agent).not.toHaveProperty('engine');
});
