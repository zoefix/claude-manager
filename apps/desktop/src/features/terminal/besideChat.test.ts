import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { goBackToChat, goesOnInTerminal, goOnInTerminal, programOf } from './besideChat';
import { closeTabByPerson } from './tabActions';
import { type TerminalTab, useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ disposeTerminal: () => {}, readTerminalTail: () => '' }));

const APP = '/Users/me/app';
const SESSION = '0f8fad5b-d9cb-469f-a165-70867728950e';
const store = () => useTerminalStore.getState();
const shown = (slot = 1) => store().tabs[store().active[slot] ?? ''] as TerminalTab;
const order = (slot = 1) => store().order[slot] ?? [];

/** A chat with Codex in which something was said; its conversation works in `sessionCwd`. */
function openChat({ cwd = APP, sessionCwd = cwd as string | null, slot = 1 } = {}): string {
  const id = store().openTab(slot, 'claude', cwd, { chat: true, provider: 'codex' });
  store().updateTab(id, { phase: 'ready' });
  showChat(id, {
    sessionId: SESSION,
    sessionCwd,
    items: [{ kind: 'user', id: 'said', text: 'hello', images: [] }],
  });
  return id;
}

afterEach(() => {
  store().closeAll();
  useChatStore.setState({ chats: {} });
});

describe('what a tab’s terminal runs', () => {
  const continues = { provider: 'codex', session: SESSION, folder: `${APP}/tree` } as const;

  it('is a login shell or `claude` in the tab’s folder, as ever', () => {
    expect(programOf({ kind: 'shell', cwd: APP })).toEqual({ kind: 'shell', cwd: APP });
    expect(programOf({ kind: 'claude', cwd: APP })).toEqual({ kind: 'claude', cwd: APP });
  });

  it('is the agent’s own program where the conversation works', () => {
    expect(programOf({ kind: 'shell', cwd: APP, continues })).toEqual({
      kind: 'shell',
      cwd: `${APP}/tree`,
      command: ['codex', 'resume', SESSION],
    });
  });
});

describe('going on in a terminal', () => {
  it('opens one right after the chat, which stays open, and shows it', () => {
    const chat = openChat();
    const last = store().openTab(1, 'shell', APP);
    goOnInTerminal(chat);
    const terminal = shown();
    expect(order()).toEqual([chat, terminal.id, last]);
    expect(terminal).toMatchObject({
      kind: 'shell',
      cwd: APP,
      chat: false,
      continues: { provider: 'codex', session: SESSION, folder: APP },
    });
    // It is no conversation of its own, and no Claude's.
    expect(terminal).not.toHaveProperty('provider');
    expect(terminal).not.toHaveProperty('resume');
  });

  it.each([
    ['on the Mac', APP, `${APP}/.claude/worktrees/fix`, `${APP}/.claude/worktrees/fix`],
    [
      'on Windows',
      'C:\\Users\\me\\app',
      '/mnt/cm-host/c/Users/me/app/.claude/worktrees/fix',
      'C:\\Users\\me\\app\\.claude\\worktrees\\fix',
    ],
  ])(
    'starts in the worktree the conversation works in, in the project: %s',
    (_, cwd, sessionCwd, folder) => {
      goOnInTerminal(openChat({ cwd, sessionCwd }));
      expect(shown()).toMatchObject({ cwd, continues: { folder } });
      expect(programOf(shown()).cwd).toBe(folder);
    },
  );

  it('starts in the tab’s folder while nobody has said where the conversation works', () => {
    goOnInTerminal(openChat({ sessionCwd: null }));
    expect(shown().continues?.folder).toBe(APP);
  });

  it('goes to the terminal it already has, while that runs', () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const terminal = shown().id;
    for (const phase of ['connecting', 'starting', 'ready'] as const) {
      store().updateTab(terminal, { phase });
      store().activateTab(1, chat);
      goOnInTerminal(chat);
      expect(shown().id, phase).toBe(terminal);
    }
    expect(order()).toEqual([chat, terminal]);
  });

  it('opens another in the place of one that ended', () => {
    const chat = openChat();
    for (const phase of ['exited', 'failed'] as const) {
      goOnInTerminal(chat);
      const ended = shown().id;
      store().updateTab(ended, { phase });
      expect(goesOnInTerminal(1, SESSION), phase).toBe(false);
      goOnInTerminal(chat);
      expect(shown().id, phase).not.toBe(ended);
      expect(order(), phase).toEqual([chat, shown().id]);
      expect(goesOnInTerminal(1, SESSION), phase).toBe(true);
    }
  });

  it('is nothing for a conversation in which nothing was said, which no program can take up', () => {
    const chat = store().openTab(1, 'claude', APP, { chat: true, provider: 'codex' });
    showChat(chat, { sessionId: null, items: [] });
    goOnInTerminal(chat);
    goOnInTerminal('gone');
    expect(order()).toEqual([chat]);
  });

  it('is each account’s own', () => {
    goOnInTerminal(openChat());
    expect(goesOnInTerminal(1, SESSION)).toBe(true);
    expect(goesOnInTerminal(2, SESSION)).toBe(false);
    expect(goesOnInTerminal(1, 'another')).toBe(false);
  });
});

describe('back in the chat', () => {
  it('is the chat that is open, and the terminal stays', () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const terminal = shown().id;
    goBackToChat(terminal);
    expect(shown().id).toBe(chat);
    expect(order()).toEqual([chat, terminal]);
  });

  it('opens it again when it was closed', () => {
    const chat = openChat({ sessionCwd: `${APP}/tree` });
    goOnInTerminal(chat);
    const terminal = shown().id;
    closeTabByPerson(chat);
    goBackToChat(terminal);
    expect(shown()).toMatchObject({
      kind: 'claude',
      chat: true,
      provider: 'codex',
      cwd: APP,
      resume: SESSION,
    });
    expect(order()).toHaveLength(2);
  });

  it('goes to the one that runs before one that ended', () => {
    const ended = openChat();
    goOnInTerminal(ended);
    const terminal = shown().id;
    store().updateTab(ended, { phase: 'exited' });
    goBackToChat(terminal);
    expect(shown().id).toBe(ended);
    const running = openChat();
    goBackToChat(terminal);
    expect(shown().id).toBe(running);
  });

  it('is nowhere for a shell', () => {
    const shell = store().openTab(1, 'shell', APP);
    openChat();
    goBackToChat(shell);
    expect(shown().id).not.toBe(shell);
    expect(order()).toHaveLength(2);
  });
});

describe('a conversation that changes under its terminal', () => {
  it('no longer has it once the chat is on a new one', () => {
    const chat = openChat();
    goOnInTerminal(chat);
    const first = shown().id;
    patchChat(chat, { sessionId: 'another' });
    goOnInTerminal(chat);
    expect(shown().id).not.toBe(first);
    expect(shown().continues?.session).toBe('another');
  });
});
