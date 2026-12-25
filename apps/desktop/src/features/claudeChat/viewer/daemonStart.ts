// Starting a chat tab's conversation on the daemon's engine (`chat.start` with the tab's host), and
// taking one up again after a reload or a relaunch from what its host says. The daemon opens the
// bridge and starts `claude`; the tab watches the conversation and shows the host's terminal once
// it runs.
import { chatHostOf, holdChatHost } from '@/features/terminal/chatHosts';
import { terminalSizeOf } from '@/features/terminal/terminalRegistry';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { chatCalls } from '@/ipc/chat';
import type { DaemonClient } from '@/ipc/client';
import { toApiError } from '@/ipc/errors';
import type { ApiError, ChatHost, ChatRef, StartChat, WorktreeStart } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { keptModel, launchEffort, launchModel, noteFolder } from '../chatTabs';
import { takeHostEnded } from '../hosting/hostEnded';
import { putBackInBox } from '../hosting/putBack';
import { currentSeam } from '../hosting/seamState';
import { isOffered } from '../models/offeredModels';
import { readFolderPrefs } from '../prefs/folderPrefs';
import { hasDesktopApp, hasTerminal, saidProvider } from '../provider';
import { logChatTab } from '../sessionLog';
import { conversationOf } from '../subSession/subSessionIds';
import { followSubSessions } from '../subSession/subSessionLinks';
import { tabProvider } from '../tabProvider';
import { takeLaunchChoice } from '../worktree/worktreeLaunch';
import type { WorktreeLaunch } from '../worktree/worktreeModel';
import { beginWorktrees } from '../worktree/worktreeSession';
import { type ChatContract, readContract, TAKE_OVER } from './chatContract';
import { handOverWaiting } from './daemonHandover';
import { actionKey, linkOf, putLink } from './daemonLink';
import { readDaemonRecord } from './daemonRecord';
import { createDaemonChat } from './daemonState';
import { putDaemonChat } from './daemonStore';
import { noteDaemonTab } from './daemonTabs';
import { watchChat } from './daemonWatch';
import { forgetEngineFailure } from './engineFailure';
import { firstView, isUnnamed, noteStandIn } from './providerStart';
import { startEffort } from './startEffort';

export type StartClient = Pick<
  DaemonClient,
  'call' | 'watchChat' | 'onConnectionChange' | 'connectionState'
>;

export interface DaemonLaunch {
  resume?: string;
  /** Nothing was said in `resume` that this window knows of: the daemon may start it afresh. */
  isUnspoken?: boolean;
  fork?: boolean;
  takesOver?: boolean;
  /** The person has `resume` back, which was taken off the list. */
  unarchive?: boolean;
  worktree?: WorktreeLaunch;
}

/** The worktree a tab's `claude` starts in, as `chat.start` takes it. */
function worktreeStartOf(launch: WorktreeLaunch): WorktreeStart {
  return {
    ...(launch.name ? { name: launch.name } : {}),
    base: launch.base,
    ...(launch.setsBase ? { setsBase: true } : {}),
    ...(launch.isExisting ? { isExisting: true } : {}),
  };
}

/** The saved conversation a tab goes on with, as `chat.start` takes it. */
function resumeOf(
  { resume, fork = false, takesOver = false, unarchive = false }: DaemonLaunch,
  { capabilities }: ChatContract,
): Pick<StartChat, 'resume'> {
  if (!resume) return {};
  // A daemon that takes no `takeOver` starts it whatever Claude Desktop has open.
  const saysSo = takesOver && !fork && capabilities.includes(TAKE_OVER);
  return {
    resume: {
      session: resume,
      isFork: fork,
      ...(saysSo ? { takeOver: true } : {}),
      ...(unarchive && !fork ? { unarchive: true } : {}),
    },
  };
}

interface Begun {
  client: StartClient;
  instance: string;
  cwd: string;
  host: ChatHost;
  chat: ChatRef;
  capabilities: readonly string[];
  /** A fork's start: `chat` is its stand-in until its plugin names it. */
  isFork?: boolean;
}

/** The tab now shows `chat`: its viewer starts, and its watch opens. */
function begin(tabId: string, begun: Begun): void {
  const { client, instance, cwd, host, chat } = begun;
  const store = useChatStore.getState();
  noteDaemonTab(tabId);
  forgetEngineFailure(tabId);
  noteFolder(tabId, instance, cwd);
  followSubSessions();
  beginWorktrees(tabId, cwd);
  putLink({
    tabId,
    calls: chatCalls(client as DaemonClient),
    client,
    instance,
    host: host.id,
    capabilities: begun.capabilities,
    chat,
    standIn: begun.isFork || isUnnamed(tabId, chat) ? chat : null,
  });
  putDaemonChat(tabId, createDaemonChat(chat, firstView(tabId)));
  // It carries on a conversation that stopped while the app was away: the conversation says why.
  const endedBy = takeHostEnded(tabId);
  if (endedBy) store.notify(tabId, 'host_ended', endedBy, Date.now());
  // What the host said since it was read stays, as that its account would not start.
  const held = chatHostOf(tabId);
  const now = held?.id === host.id ? held : host;
  holdChatHost(tabId, { ...now, engine: 'daemon', chat: now.chat ?? chat }, client);
  watchChat(tabId);
  const seam = currentSeam();
  const { waiting } = readDaemonRecord(seam?.recordOf(tabId));
  // What waited in a record from before this version goes to the daemon's queue.
  void handOverWaiting(tabId, seam ? { client, host: host.id, waiting } : null, [], (left) =>
    putBackInBox(tabId, left),
  );
}

/**
 * How a start went: true once the tab is the daemon's (or gone); `inUse` when a `claude` runs
 * the conversation already, which nothing may start a second time; `error` for any other refusal.
 */
export type DaemonStarted = true | { inUse: ApiError } | { error: ApiError };

/** Starts the tab's conversation on the daemon's engine in `host`, which runs nothing yet. */
export async function startDaemonTab(
  tabId: string,
  client: StartClient,
  host: ChatHost,
  launch: DaemonLaunch,
): Promise<DaemonStarted> {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return true;
  const { instance, cwd } = host;
  const provider = tabProvider(tabId);
  // Full access was confirmed where it was chosen: the menu asks, and a tab keeps its choice.
  const mode = tab.mode ?? readFolderPrefs(instance, cwd, provider).mode ?? undefined;
  const isResumed = Boolean(launch.resume) && !launch.isUnspoken;
  let model = launchModel(tabId);
  const kept = model || isResumed ? null : keptModel(tabId, instance, cwd);
  if (kept && (await isOffered(client, { provider, instance }, kept))) model = kept;
  const wanted = launchEffort(tabId, instance, cwd, launch.resume);
  const size = hasTerminal(provider) ? terminalSizeOf(tabId) : null;
  const parent = tab.parent ? conversationOf(tab.parent) : null;
  // A resumed session goes back to its worktree by itself.
  const worktree = launch.resume ? undefined : launch.worktree;
  const calls = chatCalls(client as DaemonClient);
  const engine = hasDesktopApp(provider) ? tab.engine : undefined;
  const [contract, effort] = await Promise.all([
    readContract(calls),
    startEffort(client, { provider, instance, engine, model, isResumed }, wanted),
  ]);
  const params: StartChat = {
    instance,
    folder: cwd,
    key: actionKey('start'),
    host: host.id,
    ...(mode ? { mode } : {}),
    ...(mode === 'bypass' ? { confirmDangerous: true } : {}),
    ...(model ? { model } : {}),
    ...(effort ? { effort } : {}),
    ...(worktree ? { worktreeStart: worktreeStartOf(worktree) } : {}),
    ...resumeOf(launch, contract),
    ...(size ? { size } : {}),
    ...(parent ? { parent } : {}),
    ...(engine ? { engine } : {}),
    ...saidProvider(provider),
  };
  let chat: ChatRef;
  try {
    ({ chat } = await calls.start(params));
  } catch (error) {
    const refusal = toApiError(error);
    if (refusal.code === 'conversation_in_use') {
      logChatTab(tabId, 'a chat tab found its conversation running', {
        place: refusal.params?.place ?? 'unknown',
      });
      return { inUse: refusal };
    }
    logChatTab(tabId, 'the daemon would not start a chat tab', { code: refusal.code });
    return { error: refusal };
  }
  if (!useTerminalStore.getState().tabs[tabId]) return true;
  // What the tab it moved from chose went on its way with the start.
  takeLaunchChoice(tabId);
  logChatTab(tabId, 'a chat tab started on the daemon engine');
  const isFork = launch.fork === true && launch.resume !== undefined;
  noteStandIn(tabId, chat, launch.resume !== undefined && !isFork);
  begin(tabId, {
    client,
    instance,
    cwd,
    host,
    chat,
    capabilities: contract.capabilities,
    isFork,
  });
  return true;
}

/**
 * A tab put back, or found again after the connection dropped: it watches its conversation again,
 * the latest the host names.
 */
export async function watchDaemonHost(
  tabId: string,
  client: StartClient,
  host: ChatHost,
): Promise<void> {
  const chat = host.chat;
  if (!chat) return;
  const link = linkOf(tabId);
  if (link && link.chat.session === chat.session) {
    if (link.watch === null) watchChat(tabId);
    return;
  }
  noteDaemonTab(tabId);
  const contract = await readContract(chatCalls(client as DaemonClient));
  if (!useTerminalStore.getState().tabs[tabId] || linkOf(tabId)) return;
  const begun = { client, instance: host.instance, cwd: host.cwd, host, chat };
  begin(tabId, { ...begun, capabilities: contract.capabilities });
}
