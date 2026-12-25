// Subagents read out of the record once somebody opens them: one at a time, kept once read, and
// asked for anew where that did not work.
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { chatCalls } from '@/ipc/chat';
import { DaemonError } from '@/ipc/errors';
import type { ErrorCode } from '@/ipc/types';
import { dropLink, putLink } from '../viewer/daemonLink';
import { FakeChatClient } from '../viewer/daemonTestKit';
import { chatRef } from '../viewer/fixtures/daemonLog';
import { type AgentProblem, pastAgentOf, usePastAgents } from './pastAgents';
import { readPastAgent } from './readPastAgent';
import { forgetTasksPanel } from './tasksPanelStore';

const TAB = 'tab';
const settle = () => new Promise((resolve) => setTimeout(resolve));

const taskOf = (id: string, state = 'done') => ({
  replies: [{ type: 'subagent', task: { id, kind: 'agent', title: id, state } }],
});
const refusal = (code: ErrorCode) => () => {
  throw new DaemonError({ code, message: '' });
};

let fake: FakeChatClient;
/** What the daemon was asked and has not answered yet, in order. */
let held: { item: string; answer: (give: () => unknown) => Promise<unknown> }[];

const asked = () =>
  fake.sent('chat.ask').map((params) => (params as { question: { item: string } }).question.item);

function link(isReader = false) {
  putLink({
    tabId: TAB,
    calls: chatCalls(fake as never),
    client: fake as never,
    instance: chatRef().instance,
    host: 'h1',
    capabilities: [],
    chat: chatRef(),
    isReader,
  });
}

/** The daemon answers the question that waits longest. */
async function answer(give?: () => unknown): Promise<void> {
  const next = held.shift();
  if (!next) throw new Error('nothing was asked');
  await next.answer(give ?? (() => taskOf(next.item)));
  await settle();
}

beforeEach(() => {
  held = [];
  fake = new FakeChatClient().answer('chat.ask', (params) => {
    const { item } = (params as { question: { item: string } }).question;
    return new Promise<() => unknown>((resolve) => {
      held.push({
        item,
        answer: async (give) => resolve(give),
      });
    }).then((give) => give());
  });
  link();
});

afterEach(() => {
  dropLink(TAB);
  usePastAgents.setState({ tabs: {} });
});

describe('a subagent of an earlier turn', () => {
  it('is on its way until it is read, and then kept', async () => {
    readPastAgent(TAB, 'c1');
    expect(pastAgentOf(TAB, 'c1')).toEqual({ state: 'reading' });
    readPastAgent(TAB, 'c1');
    await settle();
    await answer();
    expect(pastAgentOf(TAB, 'c1')).toMatchObject({ state: 'read', task: { title: 'c1' } });
    readPastAgent(TAB, 'c1');
    await settle();
    expect(asked()).toEqual(['c1']);
  });

  it.each<[ErrorCode, AgentProblem]>([
    ['instance_not_running', 'accountOff'],
    ['codex_conversation_missing', 'gone'],
    ['guest_unreachable', 'unread'],
    ['internal', 'unread'],
  ])('says why it cannot be shown after %s, and is asked for anew', async (code, why) => {
    readPastAgent(TAB, 'c1');
    await settle();
    await answer(refusal(code));
    expect(pastAgentOf(TAB, 'c1')).toEqual({ state: 'failed', why });

    readPastAgent(TAB, 'c1');
    expect(pastAgentOf(TAB, 'c1')).toEqual({ state: 'reading' });
    await settle();
    await answer();
    expect(pastAgentOf(TAB, 'c1')).toMatchObject({ state: 'read' });
  });

  it('is gone where the record knows of none', async () => {
    readPastAgent(TAB, 'c1');
    await settle();
    await answer(() => ({ replies: [{ type: 'subagent', task: null }] }));
    expect(pastAgentOf(TAB, 'c1')).toEqual({ state: 'failed', why: 'gone' });
  });

  it('that was still at work is read again the next time', async () => {
    readPastAgent(TAB, 'c1');
    await settle();
    await answer(() => taskOf('c1', 'running'));
    expect(pastAgentOf(TAB, 'c1')).toMatchObject({ state: 'read', task: { state: 'running' } });
    readPastAgent(TAB, 'c1');
    await settle();
    await answer();
    expect(pastAgentOf(TAB, 'c1')).toMatchObject({ state: 'read', task: { state: 'done' } });
  });

  it('is read as well in a tab that only shows what was said', async () => {
    link(true);
    readPastAgent(TAB, 'c1');
    await settle();
    await answer();
    expect(pastAgentOf(TAB, 'c1')).toMatchObject({ state: 'read', task: { title: 'c1' } });
  });

  it('is asked for by itself, however many are opened at once', async () => {
    const all = Array.from({ length: 12 }, (_, at) => `c${at}`);
    for (const item of all) readPastAgent(TAB, item);
    for (const [at, item] of all.entries()) {
      await settle();
      expect(asked()).toEqual(all.slice(0, at + 1));
      await answer(item === 'c3' ? refusal('internal') : undefined);
    }
    const read = all.filter((item) => pastAgentOf(TAB, item)?.state === 'read');
    expect(read).toEqual(all.filter((item) => item !== 'c3'));
  });

  it('cannot be read once the tab has let the conversation go', async () => {
    dropLink(TAB);
    readPastAgent(TAB, 'c1');
    expect(pastAgentOf(TAB, 'c1')).toEqual({ state: 'failed', why: 'unread' });

    link();
    readPastAgent(TAB, 'c1');
    readPastAgent(TAB, 'c2');
    await settle();
    dropLink(TAB);
    await answer();
    await settle();
    expect(asked()).toEqual(['c1']);
    expect(pastAgentOf(TAB, 'c2')).toEqual({ state: 'failed', why: 'unread' });
  });

  it('leaves nothing behind in a tab that is closed meanwhile', async () => {
    readPastAgent(TAB, 'c1');
    await settle();
    forgetTasksPanel(TAB);
    await answer();
    expect(usePastAgents.getState().tabs).toEqual({});
  });
});
