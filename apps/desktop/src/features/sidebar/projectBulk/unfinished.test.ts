import { afterEach, describe, expect, it, vi } from 'vitest';
import type { QueuedPrompt } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { addDraftFiles, setDraftText, useDraftStore } from '@/features/claudeChat/draft/draftStore';
import type { BackgroundTask } from '@/features/claudeChat/tasks/taskModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { chatKey, useRunningTasksStore } from '../useDaemonRunningTasks';
import { conversation, RUNS, shell } from './bulkTestKit';
import { endsAtPrompt, staysOf, unfinishedIn, unfinishedInShell } from './unfinished';

const screens = vi.hoisted(() => new Map<string, string>());
vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: () => {},
  readTerminalTail: (tabId: string) => screens.get(tabId) ?? '',
}));

const FOLDER = '/work/app';
const terminal = () => useTerminalStore.getState();

/** One taken up from the list, or a new one that nothing was said in. */
function openRow({ isNew = false } = {}) {
  const resume = isNew ? {} : { resume: 's1' };
  const id = terminal().openTab(1, 'claude', FOLDER, { chat: true, ...resume });
  terminal().updateTab(id, { phase: 'ready' });
  const row = () => conversation('s1', { tab: terminal().tabs[id] ?? null });
  return { id, row, found: () => unfinishedIn('work', row()) };
}

afterEach(() => {
  terminal().closeAll();
  useChatStore.setState({ chats: {} });
  useDraftStore.setState({ drafts: {} });
  useRunningTasksStore.setState({ chats: {} });
});

describe('what closing a conversation would cut off', () => {
  it('is nothing for one that is done, or has no tab', () => {
    const { id, found } = openRow();
    showChat(id);
    expect(found()).toBeNull();
    expect(unfinishedIn('work', conversation('s1'))).toBeNull();
  });

  it('is the turn it is in', () => {
    const { id, found } = openRow();
    showChat(id, { isRunning: true });
    expect(found()).toEqual({
      activity: 'working',
      tasks: 0,
      queued: 0,
      losesDraft: false,
      mayRun: false,
    });
  });

  it('may be a turn while only its terminal shows, until its program ended', () => {
    const { id, found } = openRow();
    showChat(id, { phase: 'unavailable', reason: 'bridge_ended' });
    expect(found()).toMatchObject({ activity: 'unknown' });
    terminal().updateTab(id, { phase: 'exited' });
    expect(found()).toBeNull();
  });

  it('is what it still runs in the background, as the list knows it', () => {
    const { id, found } = openRow();
    showChat(id);
    const task = {} as never;
    useRunningTasksStore.setState({ chats: { [chatKey('work', 's1')]: [task, task] } });
    expect(found()).toEqual({
      activity: null,
      tasks: 2,
      queued: 0,
      losesDraft: false,
      mayRun: false,
    });
  });

  it('is what it still runs in the background, as its tab knows it, and no turn', () => {
    const { id, found } = openRow();
    showChat(id, { tasks: [{ id: 'dev', state: 'running' } as BackgroundTask] });
    expect(found()).toMatchObject({ activity: null, tasks: 1 });
  });

  it('is the messages that wait, while a draft is kept for the conversation', () => {
    const { id, found } = openRow();
    showChat(id);
    setDraftText(id, 'one more thing');
    expect(found()).toBeNull();
    showChat(id, { waiting: [{} as QueuedPrompt] });
    expect(found()).toEqual({
      activity: null,
      tasks: 0,
      queued: 1,
      losesDraft: false,
      mayRun: false,
    });
  });

  it('is the draft of a new one, which is gone with its tab', () => {
    const { id, found } = openRow({ isNew: true });
    showChat(id);
    setDraftText(id, '  \n');
    expect(found()).toBeNull();
    addDraftFiles(id, [{ id: 'notes', name: 'notes.pdf', file: new Blob(['notes']) }]);
    expect(found()).toEqual({
      activity: null,
      tasks: 0,
      queued: 0,
      losesDraft: true,
      mayRun: false,
    });
  });

  it('is no turn once its program ended', () => {
    const { id, found } = openRow();
    showChat(id, { isRunning: true });
    terminal().updateTab(id, { phase: 'exited' });
    expect(found()).toBeNull();
  });
});

describe('the conversations still in the list once closed', () => {
  it('are those something was said in, and no shell is one', () => {
    const known = openRow().row();
    const fresh = openRow({ isNew: true }).row();
    expect(staysOf([known, shell('sh')])).toBe('all');
    expect(staysOf([known, fresh])).toBe('some');
    expect(staysOf([fresh, shell('sh')])).toBe('none');
    // The account's own list has it.
    expect(staysOf([{ ...fresh, indexed: RUNS }])).toBe('all');
  });
});

describe('what closing a shell would cut off', () => {
  it('knows a prompt by its end, and a download’s figure from one', () => {
    for (const line of ['me@work:~/app$ ', 'root@work:/#', '~/app ❯', 'work% ']) {
      expect(endsAtPrompt(line)).toBe(true);
    }
    for (const line of ['', 'ready in 312 ms', 'Downloading  45%', 'me@work:~$ npm run dev']) {
      expect(endsAtPrompt(line)).toBe(false);
    }
  });

  it('is nothing at the prompt or once it ended, and may be something otherwise', async () => {
    const id = terminal().openTab(1, 'shell', FOLDER);
    terminal().updateTab(id, { phase: 'ready' });
    const found = () => unfinishedInShell({ ...shell(id), tab: terminal().tabs[id] as never });
    // Its screen was never here.
    expect(await found()).toMatchObject({ mayRun: true });
    screens.set(id, 'watching for file changes…');
    expect(await found()).toMatchObject({ mayRun: true });
    screens.set(id, 'me@work:~/app$ ');
    expect(await found()).toBeNull();
    screens.set(id, 'logout');
    terminal().updateTab(id, { phase: 'exited' });
    expect(await found()).toBeNull();
  });

  it('is nothing of a conversation that goes on in a terminal: it goes on without that too', async () => {
    const continues = { provider: 'codex', session: 's1', folder: FOLDER } as const;
    const id = terminal().openTab(1, 'shell', FOLDER, { continues });
    terminal().updateTab(id, { phase: 'ready' });
    screens.set(id, 'Working (3s • esc to interrupt)');
    const row = { ...shell(id), tab: terminal().tabs[id] as never };
    expect(await unfinishedInShell(row)).toBeNull();
  });
});
