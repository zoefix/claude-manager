import { isWithin } from '@/lib/paths';
import type { DaemonClient, TerminalHandlers } from '../client';
import { provideDesktopApp } from '../desktopApp';
import { apiError, DaemonError } from '../errors';
import type { MethodName, Methods, ParamsOf, ResultOf } from '../methods';
import type { ApiError, AttachParams, SessionInfo } from '../types';
import { MockArchives } from './accountArchives';
import { MockQuotas } from './accountQuota';
import { MockAppLocation } from './appLocation';
import { AppStreams } from './appStreams';
import { MockAuth } from './auth/mockAuth';
import { createAuthState } from './auth/session';
import { avatarHandlers } from './avatars';
import { browserHandlers } from './browserHandlers';
import { MockChatHosts } from './chatHosts';
import { chatHelloHandlers, missingWatch } from './chatService';
import { MockChatSwitches } from './chatSwitches';
import { MockTabChats } from './chats/tabChats';
import { MockClaudeModels } from './claudeModels';
import { claudeOptionHandlers } from './claudeOptions';
import { MockClaudeProvider } from './claudeProvider';
import { claudeReportsOf } from './claudeReports';
import { MockCodex } from './codex/mockCodex';
import { componentHandlers } from './componentHandlers';
import { continueInDesktopHandler, desktopAnswerFromUrl } from './continueInDesktop';
import { conversationIndexHandlers } from './conversationIndex';
import { conversationHandlers, desktopLetGo } from './conversations';
import { copyRefusal } from './copyRestriction';
import { crewOf } from './crew';
import { MockAgents } from './crew/agents';
import { leadChatsOf } from './crew/leadChats';
import { addSampleOrganizations } from './crossAccount';
import { MockDeliveries } from './deliveries';
import { desktopAppModeFromUrl, MockDesktopApp } from './desktopApp';
import { devModeFromUrl, MockDeveloper } from './developer';
import { MockDeveloperAccount } from './developerAccount';
import { disksFromUrl, disksOf } from './disks';
import { MockEngines } from './engines';
import { feedbackHandlers } from './feedback';
import { createInitialState, ids } from './fixtures';
import { folderHandlers } from './folderHandlers';
import { grantsFromUrl, MockGrants } from './grants';
import { createMockHost, type MockHost } from './host';
import { hostUsageHandlers } from './hostUsage';
import { instanceHandlers } from './instanceHandlers';
import { instructionHandlers } from './instructions';
import { Lifecycle } from './lifecycle';
import { linkedWindowFromUrl } from './linkedWindow';
import { tailLogs } from './logs';
import { mcpHandlers } from './mcp';
import { MockPhoneChats, phoneChatFromUrl } from './phoneChats';
import { MockPhoneTerminals, phoneTerminalFromUrl } from './phoneTerminals';
import { MockPluginChats, pluginChatFromUrl } from './pluginChats';
import { pluginFrameHandlers } from './pluginFrames';
import { MockPlugins, pluginsModeFromUrl } from './plugins';
import { portHandlers } from './ports';
import { reportProxyHealth } from './proxyChecks';
import { proxyHandlers } from './proxyHandlers';
import { MockRemote, phoneRemoteFromUrl } from './remote';
import { MockRuntime, type RuntimeOptions } from './runtime';
import { createScenarios, type MockScenarios } from './scenarios';
import { MockSharePages, sharePagesMode } from './sharePages';
import { shortcutHandlers } from './shortcuts';
import { sshAccessHandlers } from './sshAccess';
import { MockSshServers } from './sshServers';
import { communityModeOf, MockStore, storeFlagsFromUrl } from './store';
import { communityModeFromUrl, MockStoreCommunity } from './storeCommunity';
import { systemHandlers } from './systemHandlers';
import { attachTerminal } from './terminal';
import { MockToolRuns } from './toolRuns';
import { MockTraffic } from './traffic';
import { MockUpdates } from './updates';
import { usageHandlers } from './usage';
import { MockVoice } from './voice';
import { wallpaperHandlers } from './wallpaper';
import { MockWorktrees } from './worktrees';

type AnyHandler = (params: unknown) => unknown;

/** How long a relaunched app takes to connect again. */
const RELAUNCH_CONNECT_MS = 400;

/** The mock's chat hosts, and the window going and coming back around them. */
export interface MockChatHostControls {
  hosts: MockChatHosts;
  /**
   * The window goes, as when the app quits or the page reloads: held programs go on unwatched,
   * the window's other sessions end, and the connection drops.
   */
  leaveApp(): void;
  /** The app is open again and connects. */
  returnApp(milliseconds?: number): void;
  /**
   * The window's connection to the background service breaks and comes back: the held chats'
   * streams break with it (`disconnected`), their programs go on.
   */
  breakConnection(milliseconds?: number): void;
  /** The accounts stop, as when they idle out while the app is closed. */
  stopAccounts(instances: readonly string[]): Promise<void>;
}

export interface MockConnection {
  client: DaemonClient;
  host: MockHost;
  scenarios: MockScenarios;
  chatHosts: MockChatHostControls;
  /** Claude Desktop in the accounts' Linux, as the shell would report it. */
  desktopApp: MockDesktopApp;
  dispose(): void;
}

let current: MockConnection | null = null;

/** The running mock's development controls, for the /dev/styles page. */
export function mockScenarios(): MockScenarios | null {
  return current?.scenarios ?? null;
}

/** The running mock's chat hosts, for simulating the app quitting and coming back. */
export function mockChatHosts(): MockChatHostControls | null {
  return current?.chatHosts ?? null;
}

function startLife(runtime: MockRuntime, lifecycle: Lifecycle): void {
  const clientA = runtime.state.instances.find((entry) => entry.instance.id === ids.clientA);
  if (clientA?.status.state.kind === 'starting') {
    runtime.schedule(2600, () => void lifecycle.start(clientA, 'checkingProxy'));
  }

  let extra: SessionInfo | null = null;
  runtime.schedule(18_000, () => {
    const personal = runtime.state.instances.find((entry) => entry.instance.id === ids.personal);
    if (personal?.status.state.kind !== 'running') return;
    extra = {
      id: crypto.randomUUID(),
      instance: ids.personal,
      kind: 'claude',
      client: 'cli',
      cwd: '/Users/me/Developer/app',
      origin: 'ttys007',
      startedAt: runtime.timestamp(),
    };
    runtime.state.sessions.push(extra);
    runtime.emit({ event: 'session.opened', data: structuredClone(extra) });
    runtime.setStatus(personal, { sessions: runtime.sessionCount(ids.personal) });
  });
  runtime.schedule(52_000, () => {
    const session = extra;
    if (!session || !runtime.state.sessions.includes(session)) return;
    runtime.state.sessions = runtime.state.sessions.filter((other) => other !== session);
    runtime.emit({
      event: 'session.closed',
      data: { instance: session.instance, session: session.id },
    });
    const personal = runtime.state.instances.find((entry) => entry.instance.id === ids.personal);
    if (personal) runtime.setStatus(personal, { sessions: runtime.sessionCount(ids.personal) });
  });

  const recheck = () => {
    for (const entry of runtime.state.instances) reportProxyHealth(runtime, entry);
    runtime.schedule(60_000, recheck);
  };
  runtime.schedule(60_000, recheck);
}

export function createMockConnection(options: Partial<RuntimeOptions> = {}): MockConnection {
  const runtime = new MockRuntime(createInitialState(), {
    live: options.live ?? true,
    latency: options.latency ?? 140,
    sampleConversations: options.sampleConversations ?? options.live ?? true,
    sampleOrganizations: options.sampleOrganizations ?? options.live ?? true,
    phoneChat: options.phoneChat ?? phoneChatFromUrl(),
    pluginChat: options.pluginChat ?? pluginChatFromUrl(),
  });
  if (runtime.options.sampleOrganizations) addSampleOrganizations(runtime.state);
  const traffic = new MockTraffic(runtime);
  const lifecycle = new Lifecycle(runtime, traffic);
  const auth = new MockAuth(runtime, lifecycle, createAuthState());
  const disks = disksOf(runtime);
  lifecycle.startGuard = (entry): ApiError | null =>
    auth.startRefusal() ?? copyRefusal(entry) ?? disks.startRefusal(entry);
  const location = new MockAppLocation(runtime, lifecycle);
  // `?launchBlocked` previews a launch the shell refused to start, from Downloads by default;
  // `=home`, `=busy`, `=other`, `=unreachable`, `=open`, `=reopen` and `=manual` the other cases.
  const blockedPreview =
    typeof window === 'undefined'
      ? null
      : new URLSearchParams(window.location.search).get('launchBlocked');
  if (blockedPreview !== null) location.blockLaunch(blockedPreview);
  const updates = new MockUpdates(runtime, lifecycle, location);
  const chatSwitches = new MockChatSwitches();
  const sshServers = new MockSshServers(runtime);
  const worktrees = new MockWorktrees(
    (path) => runtime.state.folders.find((folder) => isWithin(path, folder.path))?.path ?? null,
  );
  const archives = new MockArchives(runtime);
  const sharePages = new MockSharePages(runtime, () => auth.status(), sharePagesMode());
  const remote = new MockRemote(runtime, () => auth.status(), phoneRemoteFromUrl());
  const openSession = (params: AttachParams, terminalHandlers: TerminalHandlers) =>
    attachTerminal(runtime, lifecycle, worktrees, params, terminalHandlers);
  const chatHosts = new MockChatHosts(runtime, openSession, () => host.appVersion);
  const phoneTerminals = new MockPhoneTerminals(
    runtime,
    chatHosts,
    remote,
    runtime.options.live ? phoneTerminalFromUrl() : 'off',
  );
  remote.terminals = phoneTerminals;
  const startAccount = async (instance: string): Promise<ApiError | null> => {
    const entry = runtime.findInstance(instance);
    if (entry.status.state.kind === 'running') return null;
    const refusal = lifecycle.startGuard?.(entry);
    if (refusal) return refusal;
    const { state } = await lifecycle.start(entry);
    if (state.kind === 'running') return null;
    return state.kind === 'failed' ? state.error : apiError('cancelled', 'the account stopped');
  };
  const engines = new MockEngines({
    runtime,
    startAccount: async (instance) => (await startAccount(instance)) === null,
  });
  const quotas = new MockQuotas(runtime);
  const codex = new MockCodex({
    runtime,
    claude: new MockClaudeProvider(runtime, (entry) => lifecycle.setUp(entry)),
    startAccount,
    onRead: (instance) => {
      quotas.readAnew(instance);
      crewOf(runtime).readCodex(instance);
    },
  });
  const claudeModels = new MockClaudeModels(runtime, engines);
  const tabChats = new MockTabChats({
    runtime,
    hosts: chatHosts,
    worktrees,
    switches: chatSwitches,
    engines,
    models: claudeModels,
    startAccount,
    codexRefusal: (instance) => codex.chatRefusal(instance),
    codexPast: () => codex.past,
    onSessionEnd: (listener) => void lifecycle.onSessionEnd(listener),
  });
  const phoneChats = new MockPhoneChats(
    runtime,
    runtime.options.phoneChat ?? 'off',
    () => host.appVersion,
  );
  const pluginChats = new MockPluginChats(
    runtime,
    runtime.options.pluginChat ?? 'off',
    () => host.appVersion,
  );
  const toolRuns = new MockToolRuns(runtime, () => host.appVersion);
  const streams = new AppStreams();
  // One list of installed plugins for the store and the installed page alike; the store's counts
  // are the community's.
  const storeFlags = storeFlagsFromUrl();
  const plugins = new MockPlugins(runtime, storeFlags.has('none') ? 'empty' : pluginsModeFromUrl());
  const developer = new MockDeveloper(runtime, plugins, devModeFromUrl(), () =>
    Boolean(auth.status().user),
  );
  const developerAccount = new MockDeveloperAccount(runtime, {
    access: developer.storeAccess,
    recheck: (access) => developer.setAccess(access),
    isStoreOpen: () => !storeFlags.has('closed'),
  });
  const community = new MockStoreCommunity(
    () => runtime.now(),
    () => Boolean(auth.status().user),
    communityModeOf(storeFlags) ?? communityModeFromUrl(),
    (slug) => plugins.wasInstalled(slug),
  );
  const store = new MockStore(runtime, plugins, community, storeFlags, () => auth.isSignedIn());
  const system = systemHandlers(runtime, lifecycle, () => chatHosts.removeAccount(null));
  const voice = new MockVoice(runtime);
  const grants = new MockGrants(runtime, grantsFromUrl());
  const archiveHandlers = archives.handlers();
  const handlers = {
    ...chatHosts.handlers(),
    ...archiveHandlers,
    ...disks.handlers(),
    ...browserHandlers(runtime),
    ...engines.handlers(),
    ...codex.handlers(),
    ...claudeOptionHandlers(),
    ...claudeModels.handlers(),
    ...instanceHandlers(runtime, lifecycle, (instance) => chatHosts.removeAccount(instance)),
    ...usageHandlers(runtime),
    ...quotas.handlers(),
    ...hostUsageHandlers(runtime),
    ...avatarHandlers(runtime),
    ...wallpaperHandlers(runtime),
    ...proxyHandlers(runtime),
    ...folderHandlers(runtime),
    ...system,
    // Removing all data voids every pairing, as signing out does.
    'system.reset': async (params: ParamsOf<'system.reset'>) => {
      const result = await system['system.reset']?.(params);
      remote.forget();
      voice.forget();
      return result;
    },
    // Copying an account reads its sandbox: not while that moves or can't be reached.
    'account.archive.create': (params: ParamsOf<'account.archive.create'>) => {
      disks.refuseUse(runtime.findInstance(params.instanceId));
      return archiveHandlers['account.archive.create']?.(params as never);
    },
    ...voice.handlers(),
    ...remote.handlers(),
    ...feedbackHandlers(runtime),
    ...claudeReportsOf(runtime).handlers(),
    ...sharePages.handlers(),
    ...componentHandlers(runtime),
    ...shortcutHandlers(runtime),
    ...mcpHandlers(runtime),
    ...portHandlers(runtime),
    ...instructionHandlers(runtime),
    ...sshAccessHandlers(runtime),
    ...sshServers.handlers(),
    ...conversationHandlers(runtime),
    'conversations.continueInDesktop': continueInDesktopHandler(runtime, {
      tabs: tabChats,
      hosts: chatHosts,
      isOpen: (instance) => desktopApp.isUp(instance),
      answer: desktopAnswerFromUrl(),
    }),
    ...conversationIndexHandlers(runtime),
    ...crewOf(runtime).handlers(),
    ...new MockAgents(runtime).handlers((agent) => crewOf(runtime).isAtWork({ agent })),
    ...auth.handlers(),
    ...updates.handlers(),
    ...chatHelloHandlers(),
    ...tabChats.handlers(),
    ...plugins.handlers(),
    ...grants.handlers(),
    ...developer.handlers(),
    ...developerAccount.handlers(),
    ...community.handlers(),
    ...store.handlers(),
    ...pluginFrameHandlers(runtime),
  } as Partial<Record<MethodName, AnyHandler>>;
  Object.assign(handlers, phoneChats.handlers({ ...handlers }));
  Object.assign(handlers, pluginChats.handlers({ ...handlers }));
  const leadChats = leadChatsOf(runtime);
  Object.assign(handlers, leadChats.handlers({ ...handlers }));
  Object.assign(handlers, toolRuns.handlers({ ...handlers }));

  const waitForConnection = () =>
    new Promise<void>((resolve) => {
      const stop = runtime.onConnectionChange((state) => {
        if (state === 'connected') {
          stop();
          resolve();
        }
      });
    });

  const client: DaemonClient = {
    async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
      const state = runtime.connectionState();
      if (state === 'connecting') await waitForConnection();
      else if (state === 'reconnecting' || state === 'waitingForKeychain') {
        throw new DaemonError(apiError('disconnected', 'the connection to the daemon was lost'));
      }
      const handler = handlers[method];
      if (!handler) {
        throw new DaemonError(apiError('invalid_request', `unknown method ${method}`));
      }
      const latency = runtime.options.latency;
      if (latency > 0) await runtime.sleep(latency * (0.7 + Math.random() * 0.8));
      auth.guard(method);
      const result = await handler(structuredClone(params));
      return structuredClone(result) as Methods[M]['result'];
    },
    subscribe: (listener) => runtime.subscribe(listener),
    onConnectionChange: (listener) => runtime.onConnectionChange(listener),
    connectionState: () => runtime.connectionState(),
    attachTerminal: (params, terminalHandlers) =>
      streams.track((tracked) => openSession(params, tracked), terminalHandlers),
    attachSshTerminal: (params, terminalHandlers) =>
      streams.track((tracked) => sshServers.attachTerminal(params, tracked), terminalHandlers),
    startHeldTerminal: (params, slot, terminalHandlers) =>
      chatHosts.startHeld(params, slot, terminalHandlers),
    attachChatHost: (params, terminalHandlers) =>
      toolRuns.attachTerminal(params.host, terminalHandlers) ??
      leadChats.attachTerminal(params.host, terminalHandlers) ??
      pluginChats.attachTerminal(params.host, terminalHandlers) ??
      chatHosts.attach(params, terminalHandlers),
    watchChat: (params, watchHandlers) =>
      toolRuns.watch(params, watchHandlers) ??
      leadChats.watch(params, watchHandlers) ??
      pluginChats.watch(params, watchHandlers) ??
      tabChats.watch(params, watchHandlers) ??
      missingWatch(runtime, params, watchHandlers),
    tailLogs: (params, onLine) => tailLogs(runtime, params, onLine),
  };

  const host = createMockHost({
    stopAll: async () => {
      await client.call('instance.stopAll', { force: true });
    },
    installUpdate: () => updates.install(),
    live: runtime.options.live,
    appLocation: () => location.current(),
    moveToApplications: () => location.move(),
    launchBlocked: () => location.launchBlocked(),
    launchBlockedService: () => location.launchBlockedService(),
    linkedWindow: linkedWindowFromUrl,
    pickedFolder: () => disks.pickedFolder(),
  });
  const desktopApp = new MockDesktopApp(
    runtime,
    (instance) => client.call('instance.start', { instance, wait: true }),
    desktopAppModeFromUrl(),
  );
  desktopApp.onStatus(({ instance, app, phase }) => {
    if (app === undefined && phase === 'closed') desktopLetGo(runtime, instance);
  });
  provideDesktopApp(host, desktopApp);
  const scenarios = createScenarios(
    runtime,
    lifecycle,
    host,
    auth,
    updates,
    traffic,
    worktrees,
    chatSwitches,
    new MockDeliveries(runtime),
    archives,
    (instance, url) => client.call('browser.open', { instance, url }),
    sharePages,
    remote,
    chatHosts,
    tabChats,
    engines,
    phoneTerminals,
    grants,
    claudeModels,
    disks,
    codex,
    quotas,
  );
  const scene = disksFromUrl();
  if (scene) disks.play(scene, lifecycle);

  runtime.schedule(runtime.options.live ? 220 : 0, () => runtime.setConnection('connected'));
  if (runtime.options.live) {
    startLife(runtime, lifecycle);
    traffic.start();
    sshServers.start();
  }

  const connection: MockConnection = {
    client,
    host,
    scenarios,
    desktopApp,
    chatHosts: {
      hosts: chatHosts,
      leaveApp: () => {
        chatHosts.dropViewers();
        streams.closeAll();
        runtime.setConnection('reconnecting');
      },
      returnApp: (milliseconds = RELAUNCH_CONNECT_MS) => {
        runtime.schedule(milliseconds, () => runtime.setConnection('connected'));
      },
      breakConnection: (milliseconds = RELAUNCH_CONNECT_MS) => {
        chatHosts.breakViewers();
        runtime.setConnection('reconnecting');
        runtime.schedule(milliseconds, () => runtime.setConnection('connected'));
      },
      stopAccounts: async (instances) => {
        const entries = runtime.state.instances.filter((entry) =>
          instances.includes(entry.instance.id),
        );
        await Promise.all(entries.map((entry) => lifecycle.stop(entry, true)));
      },
    },
    dispose: () => {
      runtime.dispose();
      if (current === connection) current = null;
    },
  };
  current = connection;
  return connection;
}
