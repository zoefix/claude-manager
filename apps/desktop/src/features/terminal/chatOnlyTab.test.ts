// A chat tab with Codex has no terminal to wait for: the daemon's link with its agent makes it
// ready, and the end of its host ends it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import type { ChatHost, ChatHostEndedBy, ChatHostRoleStatus, ErrorCode } from '@/ipc/types';
import {
  applyChatHostEvent,
  chatHostOf,
  holdChatHost,
  releaseChatHost,
  resetChatHosts,
} from './chatHosts';
import { attachWhenStarted, forgetDaemonTerminal } from './daemonTerminal';
import { reattachTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('./terminalRegistry', () => ({ reattachTerminal: vi.fn(async () => {}) }));

const INSTANCE = '11111111-2222-4333-8444-555555555555';
const TARGET = {} as never;
const CLIENT = { call: vi.fn() } as never;
const MINUTE = 60_000;

const link = (state: ChatHostRoleStatus['state']): ChatHostRoleStatus => ({
  state,
  first: 1,
  next: 4,
  size: null,
  hasViewer: false,
});
const RUNNING = link({ kind: 'running' });
const REFUSED = { code: 'codex_not_installed', message: 'the download failed' } as const;
const NO_WORKTREE = {
  code: 'worktree_failed',
  message: 'the worktree could not be made',
  params: { reason: 'taken' },
} as const;
const FAILED = link({ kind: 'failed', error: NO_WORKTREE });
const SAID: ChatItem = { kind: 'user', id: 'u1', text: 'hello', images: [] };
const AT = '2026-01-01T00:00:00Z';

/** What the daemon says of a host with Codex in it: no terminal, ever. */
function codexHost(over: Partial<ChatHost> = {}): ChatHost {
  return {
    id: 'h1',
    instance: INSTANCE,
    cwd: '/work',
    record: {},
    revision: 1,
    appVersion: '0.1.0',
    state: { kind: 'live' },
    terminal: null,
    bridge: null,
    engine: 'daemon',
    chat: { instance: INSTANCE, session: '33333333-2222-4333-8444-555555555555' },
    provider: 'codex',
    ...over,
  };
}

const ended = (endedBy: ChatHostEndedBy, over: Partial<ChatHost> = {}) =>
  codexHost({ state: { kind: 'ended', endedBy }, ...over });

const says = (host: ChatHost) =>
  applyChatHostEvent({ event: 'chatHost.changed', data: host } as never);

let tabId = '';

function tab() {
  const opened = useTerminalStore.getState().tabs[tabId];
  if (!opened) throw new Error('no tab');
  return opened;
}

/** Opens a tab in `host` and waits for it as a start does. */
function open(host: ChatHost): Promise<void> {
  holdChatHost(tabId, host, CLIENT);
  return attachWhenStarted(tabId, TARGET, host.id);
}

beforeEach(() => {
  vi.useFakeTimers();
  tabId = useTerminalStore
    .getState()
    .openTab(2, 'claude', '/work', { chat: true, provider: 'codex' });
});

afterEach(() => {
  forgetDaemonTerminal(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
  resetChatHosts();
  expect(reattachTerminal).not.toHaveBeenCalled();
  vi.useRealTimers();
});

describe('a chat tab without a terminal', () => {
  it('is ready at once in a host whose link with Codex runs', async () => {
    await open(codexHost({ bridge: RUNNING }));
    expect(tab()).toMatchObject({ phase: 'ready', error: null });
  });

  it('is ready as soon as the link runs', async () => {
    const opened = open(codexHost());
    says(codexHost({ bridge: link({ kind: 'starting' }) }));
    expect(tab().phase).toBe('connecting');
    says(codexHost({ bridge: RUNNING }));
    await opened;
    expect(tab().phase).toBe('ready');
  });

  it('waits for as long as Codex takes to be installed', async () => {
    const opened = open(codexHost());
    await vi.advanceTimersByTimeAsync(20 * MINUTE);
    expect(tab().phase).toBe('connecting');
    says(codexHost({ bridge: RUNNING }));
    await opened;
    expect(tab().phase).toBe('ready');
  });

  it('waits no longer in a host it has left', async () => {
    void open(codexHost());
    holdChatHost(tabId, codexHost({ id: 'h2' }), CLIENT);
    await vi.advanceTimersByTimeAsync(4 * MINUTE);
    expect(tab().phase).toBe('exited');
  });

  it('says why it could not start, and starts when it is tried again', async () => {
    const opened = open(codexHost());
    says(ended('exited', { bridge: link({ kind: 'failed', error: REFUSED }) }));
    await opened;
    expect(tab()).toMatchObject({ phase: 'failed', error: REFUSED });
    await open(codexHost({ id: 'h2', bridge: RUNNING }));
    expect(tab()).toMatchObject({ phase: 'ready', error: null });
  });

  it('is over with its reason when a list says so before it was ever ready', async () => {
    const opened = open(codexHost());
    holdChatHost(tabId, ended('daemon_restarted'), CLIENT);
    await opened;
    expect(tab()).toMatchObject({
      phase: 'exited',
      held: { kind: 'ended', reason: 'daemon_restarted' },
    });
  });

  it('is over once its host is', async () => {
    await open(codexHost({ bridge: RUNNING }));
    says(ended('exited'));
    expect(tab()).toMatchObject({ phase: 'exited', endedByStop: false, exitCode: null });
    expect(tab().held).toBeUndefined();
  });

  it.each([
    ['its account stopped', 'instance_stopping', { endedByStop: true }],
    ['nobody used it', 'idle', { held: { kind: 'ended', reason: 'idle' } }],
    [
      'the background service began anew',
      'daemon_restarted',
      { held: { kind: 'ended', reason: 'daemon_restarted' } },
    ],
  ] as const)('says that %s', async (_why, endedBy, told) => {
    await open(codexHost({ bridge: RUNNING }));
    says(ended(endedBy));
    expect(tab()).toMatchObject({ phase: 'exited', ...told });
  });

  it('is over when the background service no longer has its host', async () => {
    await open(codexHost({ bridge: RUNNING }));
    applyChatHostEvent({ event: 'chatHost.removed', data: { id: 'h1' } } as never);
    expect(tab().phase).toBe('exited');
  });

  it('is over too when the end is only read in a list, after the connection was away', async () => {
    await open(codexHost({ bridge: RUNNING }));
    holdChatHost(tabId, ended('idle'), CLIENT);
    expect(tab()).toMatchObject({ phase: 'exited', held: { kind: 'ended', reason: 'idle' } });
  });

  it('stays ready while its link is made again', async () => {
    await open(codexHost({ bridge: RUNNING }));
    says(
      codexHost({
        bridge: link({ kind: 'failed', error: { code: 'codex_server_failed', message: 'gone' } }),
        recovery: { state: 'rebuilding', cause: 'bridgeEnded', attempt: 1, at: AT },
      }),
    );
    expect(tab().phase).toBe('ready');
    says(codexHost({ bridge: RUNNING }));
    expect(tab().phase).toBe('ready');
  });

  it('goes by the host it is in now, not by one it was in before', async () => {
    await open(codexHost({ bridge: RUNNING }));
    await open(codexHost({ id: 'h2', bridge: RUNNING }));
    says(ended('exited'));
    expect(tab().phase).toBe('ready');
    says(ended('exited', { id: 'h2' }));
    expect(tab().phase).toBe('exited');
  });

  describe('refused by its agent, which ran by then', () => {
    it('says why in place of a chat in which nothing was said', async () => {
      await open(codexHost({ bridge: RUNNING }));
      showChat(tabId, { items: [] });
      says(ended('exited', { bridge: FAILED }));
      expect(tab()).toMatchObject({ phase: 'failed', error: NO_WORKTREE });
      expect(tab().held).toBeUndefined();
    });

    it('says why beneath a chat that can still be read', async () => {
      await open(codexHost({ bridge: RUNNING }));
      showChat(tabId, { items: [SAID] });
      says(ended('exited', { bridge: FAILED }));
      expect(tab()).toMatchObject({ phase: 'exited', error: NO_WORKTREE });
    });

    it('says so again when it is refused before it opens once more', async () => {
      showChat(tabId, { items: [SAID] });
      const opened = open(codexHost());
      says(ended('exited', { bridge: FAILED }));
      await opened;
      expect(tab()).toMatchObject({ phase: 'failed', error: NO_WORKTREE });
    });

    it.each([
      ['its account stopped', ended('instance_stopping', { bridge: FAILED })],
      ['the background service began anew', ended('daemon_restarted', { bridge: FAILED })],
      [
        'it broke too often, which is told by itself',
        ended('exited', {
          bridge: FAILED,
          recovery: { state: 'stopped', cause: 'bridgeEnded', attempt: 3, at: AT },
        }),
      ],
    ])('keeps that to itself where %s', async (_why, host) => {
      await open(codexHost({ bridge: RUNNING }));
      says(host);
      expect(tab()).toMatchObject({ phase: 'exited', error: null });
    });
  });

  it('is let go of once it closes', async () => {
    await open(codexHost({ bridge: RUNNING }));
    useTerminalStore.getState().closeTab(tabId);
    releaseChatHost(tabId);
    says(ended('exited'));
    expect(useTerminalStore.getState().tabs[tabId]).toBeUndefined();
    expect(chatHostOf(tabId)).toBeNull();
  });
});

describe('a conversation Codex refuses once its host is up', () => {
  const SESSION = '33333333-2222-4333-8444-555555555555';
  const refused = (code: ErrorCode) =>
    ended('exited', { bridge: link({ kind: 'failed', error: { code, message: code } }) });
  const viewer = () => useChatStore.getState().viewers[tabId]?.viewer;

  function take(options: { fork?: boolean } = {}): void {
    tabId = useTerminalStore.getState().openTab(2, 'claude', '/work', {
      chat: true,
      provider: 'codex',
      resume: SESSION,
      ...options,
    });
  }

  afterEach(() => useChatStore.setState({ chats: {}, viewers: {} }));

  it.each<[ErrorCode, string]>([
    ['codex_conversation_archived', 'archived'],
    ['codex_conversation_missing', 'missing'],
  ])('leaves its tab to what was said after %s, not to a new conversation', async (code, why) => {
    take();
    const opened = open(codexHost());
    says(refused(code));
    await opened;
    expect(tab()).toMatchObject({ phase: 'exited', isPast: true, error: null, resume: SESSION });
    expect(viewer()).toMatchObject({
      chat: { instance: INSTANCE, session: SESSION },
      status: { cannotResume: why },
    });
  });

  it('does so too when the host had ended before the tab came to watch it', async () => {
    take();
    await open(refused('codex_conversation_missing'));
    expect(tab()).toMatchObject({ phase: 'exited', isPast: true });
  });

  it.each<[string, Partial<ChatHost>]>([
    ['the link with it ran by then', {}],
    [
      'that link broke and was made again',
      { recovery: { state: 'stopped', cause: 'bridgeEnded', attempt: 1, at: AT } },
    ],
  ])('does so too when %s', async (_how, over) => {
    take();
    await open(codexHost({ bridge: RUNNING }));
    expect(tab().phase).toBe('ready');
    says({ ...refused('codex_conversation_archived'), ...over });
    expect(tab()).toMatchObject({ phase: 'exited', isPast: true, error: null, resume: SESSION });
    expect(viewer()?.status.cannotResume).toBe('archived');
  });

  it('fails where a copy of it was asked for, which has nothing to show', async () => {
    take({ fork: true });
    await open(refused('codex_conversation_missing'));
    expect(tab()).toMatchObject({ phase: 'failed', error: { code: 'codex_conversation_missing' } });
    expect(viewer()).toBeUndefined();
  });

  it('fails for as long as a terminal has it, and says nothing of what was said', async () => {
    take();
    await open(refused('conversation_in_use'));
    expect(tab()).toMatchObject({ phase: 'failed', error: { code: 'conversation_in_use' } });
    expect(tab()).not.toHaveProperty('isPast');
  });
});
