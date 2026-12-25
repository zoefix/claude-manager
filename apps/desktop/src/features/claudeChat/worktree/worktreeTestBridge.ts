// Test support for the worktree modules: a chat tab whose conversation the daemon runs, played by
// hand. What the app asks its bridge through `chat.ask` waits for the test to answer it as
// `guest/claude-gui/worktrees.py` would; the session's directory and turns come as the daemon
// tells them. Only tests import this.
import { vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatControls } from '@/gen/proto';
import { DaemonError } from '@/ipc/errors';
import type { ChatDesktop } from '@/ipc/types';
import { saidProvider } from '../provider';
import { startDaemonTab } from '../viewer/daemonStart';
import { FakeChatClient, freshHost } from '../viewer/daemonTestKit';
import { chatRef, DaemonLog, INSTANCE } from '../viewer/fixtures/daemonLog';
import { DESKTOP } from '../viewer/fixtures/desktopFrame';
import type { RepoInfo, SessionWorktree, WorktreeRow } from './worktreeModel';

export const ROOT = '/work/app';
export const SESSION_ID = '11111111-2222-4333-8444-555555555555';

export const REPO: RepoInfo = {
  state: 'ready',
  root: ROOT,
  branch: 'feature/x',
  head: '6ab2677',
  defaultBranch: 'main',
  isIgnored: true,
};

export function worktreePath(name: string): string {
  return `${ROOT}/.claude/worktrees/${name}`;
}

export function row(name: string, over: Partial<WorktreeRow> = {}): WorktreeRow {
  return {
    path: worktreePath(name),
    name,
    branch: `worktree-${name}`,
    changes: null,
    ahead: null,
    lastActiveAt: null,
    session: null,
    isBusy: false,
    isLocked: false,
    ...over,
  };
}

export function sessionWorktree(
  name: string,
  over: Partial<SessionWorktree> = {},
): SessionWorktree {
  return {
    path: worktreePath(name),
    name,
    branch: `worktree-${name}`,
    isManaged: true,
    changes: 0,
    insertions: 0,
    deletions: 0,
    ahead: 0,
    ...over,
  };
}

interface Asked {
  type: string;
  requestId: string;
  [field: string]: unknown;
}

/** Lets every answer already given, and every tab already closed, reach the code that waits for it. */
export async function settled(): Promise<void> {
  if (vi.isFakeTimers()) await vi.advanceTimersByTimeAsync(0);
  else await new Promise((resolve) => window.setTimeout(resolve, 0));
}

/** Whether a command carries every field `where` names, as given. */
function isLike(command: Asked, where: Record<string, unknown>): boolean {
  return Object.entries(where).every(([field, value]) => command[field] === value);
}

interface Pending {
  asked: Asked;
  reply: (replies: readonly object[]) => void;
  fail: (error: unknown) => void;
}

/**
 * Starts the tab's conversation on a session this test plays. `hello` brings the chat up;
 * `close` is called once the daemon is told to end the tab's host;
 * `answer` gives the oldest unanswered question of a kind (and with the fields of `where`, such as
 * `{ detail: true }`) its answer; `event` plays what the session reports: its directory (`cwd`),
 * a turn starting or ending, a message sent.
 */
export function playBridge(tabId: string) {
  const asked: Pending[] = [];
  const answered = new Set<string>();
  let nextAsk = 1;
  const commands: { kind: string; [field: string]: unknown }[] = [];
  let isRefusing = false;
  const log = new DaemonLog(chatRef(SESSION_ID));
  let frame: ChatDesktop = { ...DESKTOP, chat: chatRef(SESSION_ID) };
  // The tab's host ends: once its tab closed and any removal through it is done.
  const close = vi.fn();
  const client = new FakeChatClient()
    .answer('chatHost.end', () => {
      close();
      return null;
    })
    .answer('chat.start', () => ({ chat: chatRef(SESSION_ID), host: `host-${tabId}` }))
    .answer('chat.seen', () => null)
    .answer('chat.command', (params) => {
      const { action } = params as { action: { kind: string; [field: string]: unknown } };
      if (isRefusing) throw new DaemonError({ code: 'internal', message: 'the terminal is gone' });
      commands.push(action);
      return { outcome: 'done' };
    })
    .answer('chat.ask', (params) => {
      const { question } = params as { question: Record<string, unknown> };
      return new Promise((resolve, reject) => {
        const entry: Pending = {
          asked: { ...question, requestId: `ask-${nextAsk++}` } as Asked,
          reply: (replies) => resolve({ replies }),
          fail: reject,
        };
        asked.push(entry);
      });
    });
  const tab = useTerminalStore.getState().tabs[tabId];
  const host = {
    ...freshHost(`host-${tabId}`, INSTANCE, tab?.cwd ?? ROOT),
    ...saidProvider(tab?.provider),
  };
  const started = startDaemonTab(tabId, client as never, host, {
    ...(tab?.resume ? { resume: tab.resume } : {}),
    ...(tab?.worktree ? { worktree: tab.worktree } : {}),
  });
  const push = () => {
    if (log.pending().length > 0) client.watch.push('events', log.batch());
  };
  const desktop = (patch: Partial<ChatDesktop>) => {
    frame = { ...frame, ...patch };
    client.watch.push('desktop', frame);
  };
  const sent = (type?: string): Asked[] =>
    asked
      .map((entry) => entry.asked)
      .filter((command) => type === undefined || command.type === type);
  let turns = 0;

  return {
    started,
    client,
    sent,
    close,
    async hello(fields: { baseRef?: 'fresh' | 'head' | null } = {}) {
      await started;
      client.watch.watching('main:tab').push('opened', log.opened());
      desktop({ cli: '2.1.330', ...(fields.baseRef ? { baseRef: fields.baseRef } : {}) });
      await settled();
    },
    /** What the session reports. */
    event(event: { kind: string; [field: string]: unknown }) {
      if (event.kind === 'cwd') {
        desktop({ sessionCwd: String(event.cwd) });
      } else if (event.kind === 'turn_start') {
        log.setStatus({ state: 'replying', turnStartedAt: new Date().toISOString() });
        push();
      } else if (event.kind === 'turn_end') {
        log.add(`turn-end-${++turns}`, { kind: 'turnEnd', reason: 'done', files: [] });
        log.setStatus({ state: 'idle' }, ['turnStartedAt']);
        push();
      } else if (event.kind === 'user') {
        log.add(`user-${++turns}`, {
          kind: 'user',
          text: String(event.text ?? ''),
          images: [],
          fromQueue: false,
        });
        push();
      }
    },
    /** The `chat.command` actions the tab sent, of a kind. */
    commands: (kind: string) => commands.filter((action) => action.kind === kind),
    /** The daemon turns every command away from now on. */
    refuseCommands: () => {
      isRefusing = true;
    },
    /** What the tab asked the daemon to start its conversation with. */
    startParams: async () => {
      await started;
      return client.sent('chat.start')[0] as Record<string, unknown>;
    },
    /** The session's mode, model or effort, as the daemon's engine reports them. */
    controls(patch: Partial<ChatControls>) {
      log.setControls(patch);
      push();
    },
    /** The questions of a kind that went out and have no answer yet. */
    waiting: (type: string, where: Record<string, unknown> = {}) =>
      sent(type).filter((command) => !answered.has(command.requestId) && isLike(command, where)),
    async answer(
      type: string,
      answer: object,
      where: Record<string, unknown> = {},
    ): Promise<Asked> {
      const entry = asked.find(
        ({ asked: command }) =>
          command.type === type && !answered.has(command.requestId) && isLike(command, where),
      );
      if (!entry) throw new Error(`no ${type} is waiting for an answer`);
      answered.add(entry.asked.requestId);
      entry.reply([answer]);
      await settled();
      return entry.asked;
    },
    /** The conversation ends, as when the account stops: what it was asked goes unanswered. */
    end: () => {
      log.ended('exited');
      push();
      for (const entry of asked) {
        if (answered.has(entry.asked.requestId)) continue;
        answered.add(entry.asked.requestId);
        entry.fail(new DaemonError({ code: 'not_found', message: 'the conversation ended' }));
      }
    },
  };
}

export type PlayedBridge = ReturnType<typeof playBridge>;

/** A Claude tab with the chat view, already running, in the repository's folder. */
export function openChatTab(
  options: Parameters<ReturnType<typeof useTerminalStore.getState>['openTab']>[3] = {},
  cwd = ROOT,
): string {
  const terminal = useTerminalStore.getState();
  const id = terminal.openTab(1, 'claude', cwd, { chat: true, ...options });
  terminal.updateTab(id, { phase: 'ready' });
  return id;
}

/** A tab whose chat is up and whose repository and worktrees have answered. */
export async function openReadyChat(
  options: Parameters<typeof openChatTab>[0] = {},
  rows: readonly WorktreeRow[] = [],
  repo: RepoInfo = REPO,
) {
  const tabId = openChatTab(options);
  const bridge = playBridge(tabId);
  await bridge.hello();
  await bridge.answer('repo_info', { type: 'repo_info', ...repo });
  await bridge.answer('list_worktrees', {
    type: 'worktree_list',
    isPartial: false,
    worktrees: rows,
  });
  return { tabId, bridge };
}
