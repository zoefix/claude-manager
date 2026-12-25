import { describe, expect, it } from 'vitest';
import type { ChatItem, ItemBody } from '@/gen/proto';
import { type ChatViewer, requestEarlier } from './chatViewer';
import { DaemonLog, iso, START_MS } from './fixtures/daemonLog';
import { assistantBody, toolBody, userBody } from './fixtures/messages';
import { feed, opened } from './fixtures/viewerSteps';
import { endViewer } from './viewerOver';

const NOW = START_MS + 60_000;
const bodyOf = (viewer: ChatViewer, id: string): ItemBody | undefined =>
  viewer.entries.find((entry) => entry.item.id === id)?.item.body;

/** A conversation cut short in the middle of a turn, the end of which never came. */
function cutShort() {
  const log = new DaemonLog();
  log.setStatus({ state: 'replying' });
  log.add('user-1', userBody('run it'));
  log.add('tool-1', toolBody('tool-1', 'Bash', 'command', { command: 'npm test' }));
  log.add('done-1', { ...toolBody('done-1', 'Read', 'read', {}), state: 'done' });
  log.add('card-1', {
    kind: 'card',
    ask: { kind: 'subSession', title: 'Tests', prompt: 'Run the tests' },
    state: { state: 'pending' },
  });
  log.add('assistant-1', assistantBody('half a sen'));
  return log;
}

describe('a conversation that is over', () => {
  it('leaves nothing running, waiting or streaming', () => {
    const { viewer } = opened(cutShort());
    const over = endViewer(viewer, NOW);
    expect(over.status.isLive).toBe(false);
    expect(bodyOf(over, 'tool-1')).toMatchObject({ state: 'error' });
    expect(bodyOf(over, 'card-1')).toMatchObject({ state: { state: 'cancelled' } });
    expect(bodyOf(over, 'assistant-1')).toMatchObject({ text: 'half a sen', isStreaming: false });
  });

  it('leaves what was asked in passing as it was said', () => {
    const log = new DaemonLog();
    const questions = [
      { text: 'Which colour?', options: [{ label: 'Blue' }, { label: 'Red' }], isMulti: false },
      { text: 'What is it called?', options: [], isMulti: false },
    ];
    const ask = { kind: 'question' as const, questions, isInPassing: true };
    log.add('asked-1', { kind: 'card', ask, state: { state: 'pending' } });
    const over = endViewer(opened(log).viewer, NOW);
    expect(bodyOf(over, 'asked-1')).toEqual({
      kind: 'assistant',
      text: 'Which colour?\n- Blue\n- Red\n\nWhat is it called?',
      isStreaming: false,
    });
  });

  it('keeps every item that had come to its end as it was', () => {
    const { viewer } = opened(cutShort());
    const over = endViewer(viewer, NOW);
    for (const id of ['user-1', 'done-1']) expect(bodyOf(over, id)).toBe(bodyOf(viewer, id));
    expect(over.entries).toHaveLength(viewer.entries.length);
  });

  it('stops the background tasks it left running, and only those', () => {
    const { viewer } = opened(new DaemonLog());
    const task = {
      id: 'b1',
      kind: 'shell',
      title: 'npm run dev',
      state: 'running',
      startedAt: iso(START_MS),
      isStopping: true,
    };
    const done = { ...task, id: 'b2', state: 'done', endedAt: iso(START_MS), isStopping: false };
    const desktop = { ...viewer.desktop, tasks: [task, done] } as unknown as ChatViewer['desktop'];
    const over = endViewer({ ...viewer, desktop }, NOW);
    expect(over.desktop?.tasks).toEqual([
      { ...task, state: 'stopped', endedAt: iso(NOW), isStopping: false },
      done,
    ]);
  });

  it('asks for nothing older any more, and waits for no page that was on its way', () => {
    const asked = requestEarlier(opened(cutShort(), 200, 'o1').viewer).viewer;
    expect(asked.loadingEarlier).toBe('o1');
    const over = endViewer(asked, NOW);
    expect(over).toMatchObject({ earlier: 'o1', loadingEarlier: null, pastProblem: 'ended' });
    expect(requestEarlier(over)).toEqual({ viewer: over, actions: [] });
    // The page asked for before the end is no longer waited for.
    const older: ChatItem = {
      id: 'user-0',
      order: 0,
      at: iso(START_MS),
      body: userBody('before'),
    };
    const late = feed(over, { kind: 'earlier', cursor: 'o1', page: { items: [older] } });
    expect(late.viewer).toBe(over);
  });

  it('has nothing out of reach when all of it is held', () => {
    expect(endViewer(opened(cutShort()).viewer, NOW).pastProblem).toBeNull();
  });

  it('can still be asked for what came before, where its agent’s past is read at any time', () => {
    const asked = requestEarlier(opened(cutShort(), 200, 'o1').viewer).viewer;
    const over = endViewer(asked, NOW, true);
    expect(over).toMatchObject({ loadingEarlier: null, pastProblem: null });
    expect(over.status.isLive).toBe(false);
    expect(requestEarlier(over).actions).toEqual([{ kind: 'loadEarlier', cursor: 'o1' }]);
  });
});
