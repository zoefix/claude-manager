import { expect, it } from 'vitest';
import { newsLines } from '@/features/claudeChat/crew/newsLines';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '../fixtures';
import { crewIds, goalIds, latestMockCrew } from '.';
import { nextAccountSample } from './chatSamples';
import { nextAccountIds } from './nextAccount';

it('shows a goal and a task that went on with the next account’s Codex', async () => {
  const { client } = createMockConnection({ live: false, latency: 0 });
  const crew = latestMockCrew();
  if (!crew) throw new Error('the mock made no crew');
  await client.call('crew.workers', null);
  crew.showNextAccount();

  expect(crew.project(crewIds.app).switchCodexAccounts).toBe(true);
  const { lead, leadChanges } = crew.goal(goalIds.signIn);
  expect(lead).toEqual({ worker: { codex: ids.personal }, name: 'Personal · Codex' });
  expect(leadChanges).toMatchObject([{ from: { name: 'Work · Codex' }, cause: 'nearly_full' }]);

  const task = crew.task(nextAccountIds.task);
  const used = crew.project(crewIds.app).members.find(({ id }) => id === nextAccountIds.used);
  if (!used) throw new Error('its first card is not there');
  const heard = nextAccountSample(task, used, 0).flatMap(({ body }) =>
    body.kind === 'user' ? newsLines(body.text)?.entries : [],
  );
  expect(heard).toMatchObject([
    {
      said: {
        kind: 'nextAccount',
        title: task.title,
        worker: 'Work · Codex',
        members: ['串接'],
        to: 'Research · Codex',
        toMembers: ['串接二'],
      },
    },
  ]);
});
