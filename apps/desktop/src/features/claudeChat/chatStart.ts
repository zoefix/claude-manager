// Where a chat tab's conversation starts (`stage2.md`): on the daemon's engine, in the tab's own
// host. A host that runs its conversation already goes on with it, and a conversation the
// daemon's runner runs in another host is joined there (`viewer/daemonJoin.ts`): one conversation
// never gets a second `claude`. What the daemon will not start leaves the tab saying why, to be
// tried again.
import { chatHostOf, isHostOver, releaseChatHost } from '@/features/terminal/chatHosts';
import { closingOf } from '@/features/terminal/hostEnd';
import { isConversationRunning } from '@/features/terminal/hostRuns';
import { hostErrorOf, prepareChatHost } from '@/features/terminal/hostStart';
import { chatLeftBy, releaseLeftHosts } from '@/features/terminal/leftHosts';
import {
  connectTerminal,
  reconnectTerminal,
  type SessionTarget,
  type TerminalProgram,
} from '@/features/terminal/terminalRegistry';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import type { ApiError, ChatHost } from '@/ipc/types';
import { useChatStore } from './chatStore';
import { endAsPast } from './stopped/refusedPast';
import { joinRunningHost, runningHostOf } from './viewer/daemonJoin';
import { forgetDaemonChat } from './viewer/daemonLeave';
import { type DaemonLaunch, startDaemonTab, watchDaemonHost } from './viewer/daemonStart';
import { isDaemonTab } from './viewer/daemonTabs';
import { pastBlockOf } from './viewer/pastBlock';
import type { WorktreeLaunch } from './worktree/worktreeModel';

/** What a chat tab takes up, read as it starts: filled in later, they must not start it over. */
export interface ChatTabLaunch {
  resume?: string;
  fork?: boolean;
  /** The person chose to go on in `resume` though it is open elsewhere. */
  takesOver?: boolean;
  /** They chose to have it back, which its agent had put away. */
  unarchive?: boolean;
  worktree?: WorktreeLaunch;
}

type StartedTab = Pick<TerminalTab, 'id' | 'kind' | 'cwd' | 'mode'>;

/** No program ever started in it: the daemon's runner may take it. */
function isFresh(host: ChatHost): boolean {
  return (
    host.state.kind === 'live' &&
    host.engine === 'app' &&
    host.terminal === null &&
    host.bridge === null
  );
}

function isDaemonHost(
  host: ChatHost | null,
): host is ChatHost & { chat: NonNullable<ChatHost['chat']> } {
  return host?.engine === 'daemon' && host.chat !== null && host.state.kind === 'live';
}

function fail(tabId: string, error: ApiError): void {
  if (!useTerminalStore.getState().tabs[tabId]) return;
  useTerminalStore.getState().updateTab(tabId, { phase: 'failed', error });
}

/**
 * A tab in which nothing was said goes on with the conversation its last host ran, all the same:
 * the daemon starts that again as it first was, with whatever waits in it, or takes it up when
 * something was said there after all, as from a phone.
 */
function goingOn(tabId: string, launch: ChatTabLaunch): DaemonLaunch {
  const chat = launch.resume ? null : chatLeftBy(tabId);
  return chat ? { ...launch, resume: chat.session, isUnspoken: true } : launch;
}

/**
 * The tab's conversation in `host`: watched there when the daemon runs it already, else started.
 * True once the tab shows it (or another tab here does); false when the tab says why it can't.
 */
async function onDaemon(
  tabId: string,
  target: SessionTarget,
  host: ChatHost | null,
  asked: ChatTabLaunch,
): Promise<boolean> {
  if (isDaemonHost(host)) {
    await watchDaemonHost(tabId, target.client, host);
    return true;
  }
  if (!host) {
    fail(tabId, hostErrorOf(tabId) ?? apiError('internal', 'the chat could not be kept'));
    return false;
  }
  const launch = goingOn(tabId, asked);
  const started = await startDaemonTab(tabId, target.client, host, launch);
  if (started === true) return true;
  if ('inUse' in started) {
    if (await joinIfRunning(tabId, target, launch)) return true;
    fail(tabId, started.inUse);
    return false;
  }
  if (!endAsPast(tabId, target.instance, started.error)) fail(tabId, started.error);
  return false;
}

/**
 * A tab that takes up a conversation the daemon's runner runs now watches it there instead of
 * starting it: true once it does (or another tab here shows it). A host the tab made for it
 * and never started anything in ends, as does the one it ran in before.
 */
async function joinIfRunning(
  tabId: string,
  target: SessionTarget,
  launch: DaemonLaunch,
): Promise<boolean> {
  if (!launch.resume || launch.fork) return false;
  const held = chatHostOf(tabId);
  if (held && !isFresh(held) && !isHostOver(held)) return false;
  const running = await runningHostOf(target.client, launch.resume, target.instance);
  if (!running || running.id === held?.id || !useTerminalStore.getState().tabs[tabId]) {
    return false;
  }
  if (held) {
    releaseChatHost(tabId);
    void target.client.call('chatHost.end', { host: held.id }).catch(() => {});
  }
  await joinRunningHost(tabId, target.client, running);
  return true;
}

/**
 * Shows the tab's conversation, joined where it runs or started in the tab's host; the hosts the
 * tab left before are done with then. One that could not start leaves them for the next try. One
 * whose tab closed a moment ago is waited for while its worktree is being removed or let go.
 */
async function goOn(tabId: string, target: SessionTarget, launch: ChatTabLaunch): Promise<boolean> {
  const closing = launch.resume ? closingOf(launch.resume) : null;
  if (closing) await closing;
  const isShown =
    (await joinIfRunning(tabId, target, launch)) ||
    (await onDaemon(tabId, target, await prepareChatHost(tabId, target), launch));
  if (isShown) releaseLeftHosts(tabId);
  return isShown;
}

const starting = new Map<string, Promise<void>>();

/**
 * Starts a chat tab: its host first, so the background service holds its programs; then its
 * conversation on the daemon's engine, and the terminal pane once `claude` runs there.
 */
export function startTab(tab: StartedTab, target: SessionTarget, launch: ChatTabLaunch) {
  const running = starting.get(tab.id);
  if (running) return running;
  const started = start(tab, target, launch).finally(() => starting.delete(tab.id));
  starting.set(tab.id, started);
  return started;
}

async function start(tab: StartedTab, target: SessionTarget, launch: ChatTabLaunch) {
  if ((await goOn(tab.id, target, launch)) && isDaemonTab(tab.id)) {
    connectTerminal(tab.id, target, { kind: tab.kind, cwd: tab.cwd });
  }
}

type ReopenedTab = Pick<TerminalTab, 'id' | 'kind' | 'cwd' | 'resume' | 'fork' | 'worktree'>;

/**
 * An ended or failed chat tab starts again in its host, taking its conversation up where it was
 * (`--resume` of the session the tab holds): one from before this version, which the app's own
 * engine ran, goes on here the same way. `takesOver`: the person chose to, though it is open
 * elsewhere. One that says it was put away is brought back: it offers no other way on.
 */
export async function restartTab(
  tab: ReopenedTab,
  target: SessionTarget,
  program: Extract<TerminalProgram, { kind: 'claude' | 'shell' }>,
  takesOver = false,
): Promise<void> {
  const { resume, fork, worktree } = tab;
  const unarchive = pastBlockOf(useChatStore.getState().viewers[tab.id]?.viewer) === 'archived';
  const launch = { resume, fork, takesOver, unarchive, worktree };
  const isShown = await goOn(tab.id, target, launch);
  if (isShown && isDaemonTab(tab.id)) reconnectTerminal(tab.id, target, program);
}

/** Whether the tab's own `claude` still runs in its host for the daemon's engine. */
export function isDaemonRunning(tabId: string): boolean {
  const host = chatHostOf(tabId);
  return isDaemonHost(host) && isConversationRunning(host);
}

/**
 * The daemon could not keep running the tab's conversation, which went on in its terminal: that
 * ends, and the conversation starts again in a host of its own, taking the session up.
 */
export async function reopenAfterFailure(tabId: string, target: SessionTarget): Promise<void> {
  const held = releaseChatHost(tabId);
  forgetDaemonChat(tabId);
  if (held) await held.client.call('chatHost.end', { host: held.host.id }).catch(() => {});
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return;
  await restartTab(tab, target, { kind: tab.kind === 'shell' ? 'shell' : 'claude', cwd: tab.cwd });
}
