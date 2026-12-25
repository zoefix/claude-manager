import { describe, expect, it } from 'vitest';
import type { CrewMember, CrewWorker, HostAgent } from '@/ipc/types';
import { patchForWorker } from './WhoPanel';

const agent = (id: string, cli?: string): HostAgent => ({
  id,
  name: id,
  kind: cli ? 'cli' : 'codex',
  ...(cli ? { cli: { id: cli, name: cli } } : {}),
  program: `/opt/${id}`,
  args: [],
  concurrency: 1,
});
const agents = [agent('a1', 'opencode'), agent('a2', 'opencode'), agent('a3', 'vibe'), agent('a4')];
const worker = (id: string): CrewWorker =>
  ({ worker: { agent: id }, name: id, kind: id === 'a4' ? 'codex' : 'cli' }) as CrewWorker;
const member = { id: 'm1', name: '卡片', worker: { agent: 'a1' } } as CrewMember;
const claude = { worker: { account: 'x' }, name: 'Work', kind: 'account' } as CrewWorker;
const codexOf = (account: string) =>
  ({ worker: { codex: account }, name: `${account} · Codex`, kind: 'account' }) as CrewWorker;

describe('handing a card to someone else', () => {
  const clears = (from: string, to: string) =>
    'model' in patchForWorker(member, worker(from), worker(to), agents);

  it('keeps the model and effort between two of the same agent CLI alone', () => {
    expect(clears('a1', 'a2')).toBe(false);
    expect(clears('a1', 'a3')).toBe(true);
    expect(clears('a1', 'a4')).toBe(true);
    expect(patchForWorker(member, null, worker('a2'), agents)).toMatchObject({
      worker: { agent: 'a2' },
      model: undefined,
      effort: undefined,
      tier: undefined,
    });
  });

  it('keeps them between two accounts’ Codex, and not with an account’s other agent', () => {
    expect('model' in patchForWorker(member, codexOf('x'), codexOf('y'), agents)).toBe(false);
    for (const [from, to] of [
      [claude, codexOf('x')],
      [codexOf('x'), claude],
      // This computer's own Codex lists its own models.
      [worker('a4'), codexOf('x')],
      [codexOf('x'), worker('a4')],
    ] as const) {
      expect(patchForWorker(member, from, to, agents)).toMatchObject({
        worker: to.worker,
        workerName: to.name,
        model: undefined,
        effort: undefined,
        tier: undefined,
      });
    }
  });

  it('lets an account’s Codex lead, without a choice of sign-in', () => {
    const lead = { ...member, worker: { account: 'x' }, isLead: true, engine: 'desktop' as const };
    const patch = patchForWorker(lead, claude, codexOf('x'), agents);
    expect(patch).toHaveProperty('engine', undefined);
    expect(patch).not.toHaveProperty('isLead');
    expect(patchForWorker(lead, claude, worker('a4'), agents)).toHaveProperty('isLead', undefined);
  });
});
