import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { CrewWorker, NewCrewProject, TeamMemberRef } from '@/ipc/types';
import type { MockCodexCase } from '../codex/cases';
import { ids } from '../fixtures';
import { crewIds, goalIds, latestMockCrew } from '.';
import { codexIds } from './codex';
import { workerKey } from './samples';

const CLAUDE = workerKey({ account: ids.personal });
const CODEX = workerKey({ codex: ids.personal });

async function connect() {
  const { client, scenarios } = createMockConnection({ live: false, latency: 0 });
  const crew = latestMockCrew();
  if (!crew) throw new Error('the mock made no crew');
  // Nobody hears of anything before it is connected.
  await client.call('crew.workers', null);
  const keys = async () =>
    (await client.call('crew.workers', null)).map(({ worker }) => workerKey(worker));
  const worker = async (key: string) =>
    (await client.call('crew.workers', null)).find((each) => workerKey(each.worker) === key);
  /** Until the crew heard of it, which an event tells it. */
  const heard = () => Promise.resolve();
  const play = (which: MockCodexCase) => {
    scenarios.codex.play(2, which);
    return heard();
  };
  return { client, crew, keys, worker, play, heard };
}

describe('an account’s Codex among the workers', () => {
  it('comes after the account’s Claude, with usage of its own, and goes with it', async () => {
    const { keys, worker, play } = await connect();
    const before = await keys();
    expect(before).not.toContain(CODEX);
    await play('signedIn');
    expect(await keys()).toEqual(before.flatMap((key) => (key === CLAUDE ? [key, CODEX] : [key])));
    const codex = await worker(CODEX);
    expect(codex).toMatchObject({ kind: 'account', state: 'ready' });
    expect(codex?.windows?.map(({ window, source }) => [window, source])).toEqual([
      ['five_hour', 'agent_command'],
      ['weekly', 'agent_command'],
    ]);
    await play('none');
    expect(await keys()).toEqual(before);
  });

  it('has both called by whose they are, wherever they are named, as long as it is there', async () => {
    const { crew, worker, play } = await connect();
    const names = async () => {
      const { members } = crew.project(crewIds.app);
      const { lead, leadChanges = [] } = crew.goal(goalIds.signIn);
      return {
        worker: (await worker(CLAUDE))?.name,
        card: members.find(({ id }) => id === crewIds.frontend)?.workerName,
        task: crew.task('t00002').workerName,
        lead: lead?.name,
        led: leadChanges.map(({ from, to }) => [from?.name, to.name]),
      };
    };
    const called = (name: string) => ({
      worker: name,
      card: name,
      task: name,
      lead: name,
      led: [['Work', name]],
    });
    expect(await names()).toEqual(called('Personal'));
    await play('signedIn');
    expect(await names()).toEqual(called('Personal · Claude'));
    expect((await worker(CODEX))?.name).toBe('Personal · Codex');
    await play('none');
    expect(await names()).toEqual(called('Personal'));
  });

  it('goes by the account’s name where that has Codex alone', async () => {
    const { crew, worker, play, heard } = await connect();
    await play('signedIn');
    const entry = crew.runtime.findInstance(ids.personal);
    entry.instance = { ...entry.instance, hasClaude: false };
    crew.runtime.instanceChanged(entry);
    await heard();
    expect(await worker(CLAUDE)).toBeUndefined();
    expect((await worker(CODEX))?.name).toBe('Personal');
  });

  it.each<[MockCodexCase, Partial<CrewWorker>]>([
    ['signedOut', { state: 'unavailable', problem: 'signed_out' }],
    ['ended', { state: 'unavailable', problem: 'signed_out' }],
    ['leftBehind', { state: 'unavailable', problem: 'signed_out' }],
    ['installFailed', { state: 'unavailable', problem: 'program_missing' }],
    ['serverFailed', { state: 'unavailable', problem: 'cannot_start' }],
  ])('cannot work for a reason of its own (%s) until that is mended', async (which, stands) => {
    const { worker, play } = await connect();
    await play(which);
    expect(await worker(CODEX)).toMatchObject(stands);
    expect(await worker(CLAUDE)).toMatchObject({ state: 'working' });
    await play('signedIn');
    const mended = await worker(CODEX);
    expect(mended).toMatchObject({ state: 'ready' });
    expect(mended).not.toHaveProperty('problem');
  });

  it('is tried again apart from the account’s Claude', async () => {
    const { client, crew, worker, play } = await connect();
    crew.showCodex('resting');
    await play('signedIn');
    crew.changeWorker(CLAUDE, { state: 'resting' });
    expect(crew.task(codexIds.task).wait).toMatchObject({ reason: 'resting' });
    expect(await worker(CODEX)).toMatchObject({ state: 'resting' });
    await client.call('crew.endRest', { codex: ids.personal });
    expect(await worker(CODEX)).toMatchObject({ state: 'ready' });
    expect(await worker(CLAUDE)).toMatchObject({ state: 'resting' });
  });

  it('is read with the account’s usage, where the account has it', async () => {
    const { client, play } = await connect();
    const read = () => client.call('instance.quota', { instance: ids.personal });
    expect(await read()).not.toHaveProperty('codex');
    await play('signedIn');
    const { codex } = await read();
    expect(codex?.windows.map(({ kind }) => kind)).toEqual(['fiveHour', 'weekly']);
  });
});

describe('an account’s Codex at work', () => {
  it.each<[Pick<NewCrewProject, 'leadProvider'>, TeamMemberRef, string]>([
    [{ leadProvider: 'codex' }, { codex: ids.personal }, 'Personal · Codex'],
    [{ leadProvider: 'claude' }, { account: ids.personal }, 'Personal · Claude'],
    [{}, { account: ids.personal }, 'Personal · Claude'],
  ])('leads a new project where that says so: %o', async (said, worker, workerName) => {
    const { client, play } = await connect();
    await play('signedIn');
    const folders = ['/Users/me/app'];
    const asked = { folders, lead: ids.personal, ...said };
    const { members } = await client.call('crew.createProject', asked);
    expect(members).toMatchObject([{ isLead: true, worker, workerName }]);
  });

  it('takes over a task in a conversation of its own, with no terminal', async () => {
    const { client, crew, play } = await connect();
    crew.showCodex('working');
    await play('signedIn');
    const { session: before, host } = crew.task('t00002');
    expect(host).toBeDefined();
    const taken = await client.call('crew.moveTask', { task: 't00002', member: codexIds.card });
    expect(taken.worker).toEqual({ codex: ids.personal });
    expect(taken.session).not.toBe(before);
    expect(taken.chat).toEqual({ instance: ids.personal, session: taken.session });
    expect(taken).not.toHaveProperty('host');
  });
});
