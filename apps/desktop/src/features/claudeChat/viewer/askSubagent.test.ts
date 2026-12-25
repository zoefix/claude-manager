// What a subagent did, asked of the daemon: its task as the panel has them, or why there is none.
import { afterEach, describe, expect, it } from 'vitest';
import type { DesktopTask } from '@/gen/proto';
import { chatCalls } from '@/ipc/chat';
import { DaemonError } from '@/ipc/errors';
import { askSubagent } from './daemonAsk';
import { type DaemonLink, dropLink, putLink } from './daemonLink';
import { FakeChatClient } from './daemonTestKit';
import { chatRef } from './fixtures/daemonLog';

const TAB = 'tab';
const AT = '2026-12-20T08:00:00Z';

const TASK: DesktopTask = {
  id: 'c1',
  kind: 'agent',
  title: 'Look for it',
  detail: '',
  command: '',
  state: 'done',
  isBackground: true,
  startedAt: AT,
  endedAt: '2026-12-20T08:01:30Z',
  cliId: 'thread-1',
  steps: [
    {
      id: 's1',
      tool: 'Bash',
      input: { command: 'npm publish' },
      state: 'stopped',
      output: '',
      startedAt: AT,
      isBlocked: false,
      isRefused: true,
    },
  ],
  stepCount: 1,
  summary: '',
  result: 'Two places.',
  isHandedBack: false,
  model: 'gpt-lab-mini',
};

function linked(answer: () => unknown): { link: DaemonLink; fake: FakeChatClient } {
  const fake = new FakeChatClient().answer('chat.ask', answer);
  const link = putLink({
    tabId: TAB,
    calls: chatCalls(fake as never),
    client: fake as never,
    instance: chatRef().instance,
    host: 'h1',
    capabilities: [],
    chat: chatRef(),
  });
  return { link, fake };
}

afterEach(() => dropLink(TAB));

describe('what a subagent did', () => {
  it('is asked for by the item that started it, and comes as a task', async () => {
    const { link, fake } = linked(() => ({ replies: [{ type: 'subagent', task: TASK }] }));
    const task = await askSubagent(link, 'c1');
    expect(fake.sent('chat.ask')).toEqual([
      { chat: chatRef(), question: { type: 'read_subagent', item: 'c1' } },
    ]);
    expect(task).toMatchObject({ id: 'c1', result: 'Two places.', model: 'gpt-lab-mini' });
    expect(task?.steps).toEqual([expect.objectContaining({ id: 's1', isRefused: true })]);
    expect(task && task.endedAt !== null && task.startedAt !== null).toBe(true);
  });

  it.each([
    { replies: [{ type: 'subagent', task: null }] },
    { replies: [{ type: 'subagent' }] },
    { replies: [] },
  ])('is nothing where the record has nothing of it: %j', async (answer) => {
    const { link } = linked(() => answer);
    await expect(askSubagent(link, 'c1')).resolves.toBeNull();
  });

  it('fails with what the daemon says', async () => {
    const { link } = linked(() => {
      throw new DaemonError({ code: 'instance_not_running', message: '' });
    });
    await expect(askSubagent(link, 'c1')).rejects.toMatchObject({
      apiError: { code: 'instance_not_running' },
    });
  });
});
