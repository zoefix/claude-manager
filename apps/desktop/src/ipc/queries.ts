import { keepPreviousData, useIsFetching, useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useState } from 'react';
import { useDaemon } from './DaemonProvider';
import type { DiskMoveMap, DiskMoveReading } from './diskMoves';
import { toApiError } from './errors';
import type { DeliveryMap, ProgressMap } from './events';
import type { ProxyReport, ProxyReports } from './proxyChecks';
import { queryKeys } from './queryKeys';
import type { TrafficReading } from './traffic';
import type {
  AgentOptionsQuery,
  ClaudeEngine,
  DeliveryUpdate,
  InstanceId,
  InstanceView,
  Progress,
  ProxyId,
  ProxyServer,
  SignInOptions,
  SshServer,
} from './types';
import { readUsage, USAGE_INTERVAL, type UsageReading } from './usage';

export function useInstances() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.instances,
    queryFn: () => client.call('instance.list', null),
  });
}

export function useInstanceBySlot(slot: number): InstanceView | undefined {
  return useInstances().data?.find((view) => view.instance.slot === slot);
}

export function useInstanceById(id: InstanceId | null | undefined): InstanceView | undefined {
  return useInstances().data?.find((view) => view.instance.id === id);
}

/** What an account can have added to every new `claude` session; the daemon's fixed catalog. */
export function useClaudeLaunchOptions() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.claudeLaunchOptions,
    queryFn: () => client.call('claude.launchOptions', null),
    staleTime: Number.POSITIVE_INFINITY,
  });
}

/**
 * The models and efforts an account's Claude Code offers with one of its engines, asked once;
 * `claude.modelsChanged` keeps them current. `refetch` has the daemon read an old list again
 * behind its answer.
 */
export function useClaudeModels(
  instance: InstanceId | null | undefined,
  engine: ClaudeEngine,
  { isEnabled = true }: { isEnabled?: boolean } = {},
) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.claudeModels(instance ?? '', engine),
    queryFn: () => client.call('claude.models', { instance: instance ?? '', engine }),
    enabled: isEnabled && Boolean(instance),
    staleTime: Number.POSITIVE_INFINITY,
  });
}

export function useProxies() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.proxies,
    queryFn: () => client.call('proxy.list', null),
  });
}

export function useProxy(id: string | null | undefined): ProxyServer | undefined {
  return useProxies().data?.find((proxy) => proxy.id === id);
}

/** The last check of every proxy that has one. */
export function useProxyReports(): ProxyReports {
  const queries = useQueryClient();
  const { data } = useQuery({
    queryKey: queryKeys.proxyReports,
    queryFn: () => queries.getQueryData<ProxyReports>(queryKeys.proxyReports) ?? {},
    initialData: {},
    staleTime: Number.POSITIVE_INFINITY,
  });
  return data;
}

export function useProxyReport(id: ProxyId | null | undefined): ProxyReport | undefined {
  const reports = useProxyReports();
  return id ? reports[id] : undefined;
}

/** Whether a test of this proxy is running. */
export function useIsCheckingProxy(id: ProxyId | null | undefined): boolean {
  return useIsFetching({ queryKey: queryKeys.proxyCheck(id ?? '') }) > 0 && Boolean(id);
}

export function useFolders() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.folders,
    queryFn: () => client.call('folder.list', null),
  });
}

export function usePreferences() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.preferences,
    queryFn: () => client.call('prefs.get', null),
  });
}

export function useSystemStatus() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.system,
    queryFn: () => client.call('system.status', null),
  });
}

export function useSessions(instance: InstanceId | null | undefined) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.sessions(instance ?? ''),
    queryFn: () => client.call('instance.sessions', { instance: instance ?? '' }),
    enabled: Boolean(instance),
  });
}

/** Where each conversation asked about started: the account, or `null` for this computer. */
export type ConversationOrigins = Readonly<Record<string, InstanceId | null>>;

/**
 * Where each of `sessions` started, read in one call per list. Every session asked about has an
 * answer, so while a longer list is read the earlier answers can stay on screen.
 */
export function useConversationOrigins(sessions: readonly string[], enabled: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.conversationOrigins(sessions),
    queryFn: async (): Promise<ConversationOrigins> => {
      const origins = await client.call('conversations.origins', { sessions: [...sessions] });
      const started = new Map(origins.map((origin) => [origin.session, origin.instance]));
      return Object.fromEntries(sessions.map((session) => [session, started.get(session) ?? null]));
    },
    enabled: enabled && sessions.length > 0,
    placeholderData: keepPreviousData,
    retry: false,
  });
}

/**
 * How each account's conversation sync is doing (`docs/conversation-sync.md`). No event says
 * when a view is mounted or its projects change, so the settings page asks every few seconds.
 */
export function useConversationSyncStatus(poll = false) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.conversationSync,
    queryFn: () => client.call('conversations.status', null),
    staleTime: 0,
    refetchOnMount: 'always',
    refetchOnWindowFocus: true,
    refetchInterval: poll ? 4_000 : false,
    refetchIntervalInBackground: false,
    retry: false,
  });
}

/** Progress within the current boot phase, such as first-time setup. */
export function useBootProgress(instance: InstanceId | null | undefined): Progress | undefined {
  const { data } = useQuery({
    queryKey: queryKeys.progress,
    queryFn: (): ProgressMap => ({}),
  });
  return instance ? data?.[instance] : undefined;
}

/** Account copies from the company that are downloading or importing now, oldest first. */
export function useDeliveries(): DeliveryUpdate[] {
  const { data } = useQuery({
    queryKey: queryKeys.deliveries,
    queryFn: (): DeliveryMap => ({}),
  });
  return data ? Object.values(data) : [];
}

/** The latest network sample of a running account, or `null` before the first one. */
export function useTraffic(instance: InstanceId): TrafficReading | null {
  const { data } = useQuery({
    queryKey: queryKeys.traffic(instance),
    queryFn: (): TrafficReading | null => null,
    initialData: null,
    staleTime: Number.POSITIVE_INFINITY,
  });
  return data;
}

/**
 * What a running account costs this computer, read every two seconds while `isWatching` and the
 * window is visible; nothing is asked otherwise. With `withLinux`, Linux's own view comes along
 * (the daemon asks Linux at most every ten seconds). Each reading is folded into the lines.
 */
export function useInstanceUsage(
  instance: InstanceId,
  { isWatching, withLinux }: { isWatching: boolean; withLinux: boolean },
) {
  const client = useDaemon();
  const queries = useQueryClient();
  const queryKey = queryKeys.usage(instance);
  return useQuery({
    queryKey,
    queryFn: async (): Promise<UsageReading> => {
      const usage = await client.call('instance.usage', { instance, linux: withLinux });
      return readUsage(queries.getQueryData<UsageReading>(queryKey), usage, Date.now());
    },
    enabled: isWatching,
    staleTime: 0,
    gcTime: 5 * 60_000,
    refetchInterval: isWatching ? USAGE_INTERVAL : false,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: 'always',
    retry: false,
  });
}

const QUOTA_INTERVAL = 30_000;

/**
 * What an account has used of its quotas, as last read (`instance.quota`), looked up again while
 * `isWatching`. The daemon has it at hand: this asks nobody for a newer one, as
 * `features/quota/useFreshQuota.ts` does.
 */
export function useInstanceQuota(instance: InstanceId | null, isWatching: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.quota(instance ?? ''),
    queryFn: () => client.call('instance.quota', { instance: instance ?? '' }),
    enabled: isWatching && instance !== null,
    staleTime: 0,
    gcTime: 5 * 60_000,
    refetchInterval: QUOTA_INTERVAL,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: 'always',
    retry: false,
  });
}

/**
 * This computer's memory, processors and agent runs (`host.usage`), asked every two seconds
 * while `isWatching` (陣容 on screen, its window in sight) and never otherwise. The last reading
 * stays shown while the next one comes; the first after a pause takes about a second.
 */
export function useHostUsage(isWatching: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.hostUsage,
    queryFn: () => client.call('host.usage', null),
    enabled: isWatching,
    staleTime: 0,
    gcTime: 60_000,
    refetchInterval: isWatching ? USAGE_INTERVAL : false,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: 'always',
    retry: false,
  });
}

/** Asks the login shell each time it is shown, since shell files change outside the app. */
export function useShortcuts() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.shortcuts,
    queryFn: () => client.call('shortcuts.status', null),
    staleTime: 0,
    refetchOnMount: 'always',
  });
}

export function useDoctor(enabled: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.doctor,
    queryFn: () => client.call('system.doctor', null),
    enabled,
    staleTime: 0,
  });
}

export function useComponents() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.components,
    queryFn: () => client.call('components.list', null),
  });
}

/** Registered SSH servers, by name. */
export function useSshServers() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.sshServers,
    queryFn: () => client.call('sshServer.list', null),
  });
}

export function useSshServer(id: string | null | undefined): SshServer | undefined {
  return useSshServers().data?.find((server) => server.id === id);
}

/**
 * What each SSH server is doing now. Nothing announces it, so a page that shows it polls,
 * and only while the window is in front.
 */
export function useSshActivity(poll = false) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.sshActivity,
    queryFn: () => client.call('sshServer.activity', null),
    staleTime: 0,
    refetchOnMount: 'always',
    refetchOnWindowFocus: true,
    refetchInterval: poll ? 3_000 : false,
    refetchIntervalInBackground: false,
  });
}

/** The importable hosts of `~/.ssh/config`, read again whenever asked for. */
export function useSshConfigHosts(enabled: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.sshConfigHosts,
    queryFn: () => client.call('sshServer.scanConfig', null),
    enabled,
    staleTime: 0,
    gcTime: 0,
    refetchOnMount: 'always',
    refetchOnWindowFocus: false,
    retry: false,
  });
}

/** What the git guard took out of shared repositories, newest first. */
export function useGuardItems() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.guard,
    queryFn: () => client.call('guard.list', null),
  });
}

/**
 * The MCP servers offered to the accounts. Claude Code's settings change outside the app and no
 * event says so. The management page also polls while visible to show terminal edits.
 */
export function useMcpServers(poll = false) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.mcp,
    queryFn: () => client.call('mcp.list', null),
    staleTime: 0,
    refetchOnMount: 'always',
    refetchOnWindowFocus: true,
    refetchInterval: poll ? 5_000 : false,
    refetchIntervalInBackground: false,
  });
}

/** Who controls this computer through the built-in `host` server, and what it may do. */
export function useHostStatus(poll = false) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.host,
    queryFn: () => client.call('host.status', null),
    staleTime: 0,
    refetchOnMount: 'always',
    refetchOnWindowFocus: true,
    refetchInterval: poll ? 3_000 : false,
    refetchIntervalInBackground: false,
  });
}

/** Measured when asked: walking the data folder can take a few seconds. */
export function useDiskUsage() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.diskUsage,
    queryFn: () => client.call('system.diskUsage', null),
    staleTime: 60_000,
  });
}

/** Where accounts' sandboxes are and may go, with each place's free space. */
export function useDiskLocations(options: { enabled?: boolean; fresh?: boolean } = {}) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.diskLocations,
    queryFn: () => client.call('diskLocation.list', null),
    enabled: options.enabled,
    // Free space changes with no event, so what decides by it asks again as it opens.
    staleTime: options.fresh ? 0 : 30_000,
    refetchOnMount: options.fresh ? 'always' : true,
  });
}

/** How moving an account's sandbox goes; undefined before the first report, or without a move. */
export function useDiskMove(instance: InstanceId): DiskMoveReading | undefined {
  const { data } = useQuery({
    queryKey: queryKeys.diskMoves,
    queryFn: (): DiskMoveMap => ({}),
  });
  return data?.[instance];
}

/** Who is signed in, and whether the server can be reached. */
export function useAuthStatus() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.auth,
    queryFn: () => client.call('auth.status', null),
  });
}

/** What the daemon answers whenever the server can't say: the check, and nothing in the browser. */
const UNKNOWN_SIGN_IN_OPTIONS: SignInOptions = {
  turnstile: true,
  methods: { github: false, google: false, passkey: false },
};

/**
 * Whether sending a code needs the human check, and the ways of signing in in the browser, read
 * afresh each time signing in starts. A failed call counts as the daemon's own answer whenever
 * the server can't say: the check, and none of the browser's ways.
 */
export function useSignInOptions(enabled = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.signInOptions,
    queryFn: () => client.call('auth.signInOptions', null).catch(() => UNKNOWN_SIGN_IN_OPTIONS),
    staleTime: 0,
    refetchOnMount: 'always',
    retry: false,
    enabled,
  });
}

/** Asking again won't help: a server without passkeys (`not_found`), or nobody signed in. */
const MEMBERSHIP_FINAL = new Set(['not_found', 'auth_required', 'rate_limited']);

const retryMembership = (failures: number, error: Error) =>
  failures < 1 && !MEMBERSHIP_FINAL.has(toApiError(error).code);

/**
 * The signed-in person's passkeys, oldest first. They live on the server and nothing says when
 * they change, so they are read whenever shown, and every `refetchInterval` while one is being
 * added in the browser.
 */
export function usePasskeys(refetchInterval: number | false = false) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.passkeys,
    queryFn: () => client.call('auth.passkeys', null),
    staleTime: 0,
    refetchOnMount: 'always',
    refetchInterval,
    refetchIntervalInBackground: true,
    retry: retryMembership,
  });
}

/** The GitHub and Google accounts the signed-in person signed in with, read whenever shown. */
export function useLinkedIdentities() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.identities,
    queryFn: () => client.call('auth.identities', null),
    staleTime: 0,
    refetchOnMount: 'always',
    retry: retryMembership,
  });
}

/** Whether a newer version exists, and how far getting it has come. */
export function useUpdateStatus() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.update,
    queryFn: () => client.call('update.status', null),
  });
}

/** The titles the person gave an account's conversations, and which are pinned. */
export function useConversationLabels(instance: InstanceId | null) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.conversationLabels(instance ?? ''),
    queryFn: () => client.call('conversations.labels', { instance: instance ?? '' }),
    enabled: instance !== null,
  });
}

/** How long an index read counts as fresh: refreshed on focus and by the daemon's event. */
const INDEX_FRESH_MS = 15_000;
/** Activity elsewhere only moves a conversation up; a slow refresh is enough for that. */
const INDEX_REFRESH_MS = 60_000;

/**
 * Every conversation of the account (`conversations.index`), while something shows them. The
 * daemon tells when they change; a slow timer catches the newest activity in between.
 */
export function useConversationIndex(instance: InstanceId | null) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.conversationIndex(instance ?? ''),
    queryFn: () => client.call('conversations.index', { instance: instance ?? '' }),
    enabled: instance !== null,
    staleTime: INDEX_FRESH_MS,
    refetchInterval: INDEX_REFRESH_MS,
    refetchIntervalInBackground: false,
    retry: false,
  });
}

/** Agents on this computer, for 協作's members. */
export function useHostAgents() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.hostAgents,
    queryFn: () => client.call('team.agents', null),
  });
}

/**
 * The models an agent program offers, asked of the program itself through the daemon, which
 * keeps the answer a few minutes; `refresh` asks the program again.
 */
export function useAgentOptions(
  { kind, cli, program, codexHome }: Omit<AgentOptionsQuery, 'refresh'>,
  enabled: boolean,
) {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const queryKey = queryKeys.agentOptions(kind, cli, program, codexHome);
  const query = useQuery({
    queryKey,
    queryFn: () =>
      client.call('team.agentOptions', { kind, cli, program, codexHome, refresh: false }),
    enabled,
    staleTime: 5 * 60_000,
    retry: false,
  });
  const [isRefreshing, setIsRefreshing] = useState(false);
  const refresh = useCallback(async () => {
    setIsRefreshing(true);
    try {
      const asked = { kind, cli, program, codexHome, refresh: true };
      const fresh = await client.call('team.agentOptions', asked);
      queryClient.setQueryData(queryKeys.agentOptions(kind, cli, program, codexHome), fresh);
    } finally {
      setIsRefreshing(false);
    }
  }, [client, queryClient, kind, cli, program, codexHome]);
  return { ...query, refresh, isRefreshing };
}

/** Agent programs found on this computer, looked for when asked. */
export function useDetectedAgents(enabled: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.detectedAgents,
    queryFn: () => client.call('team.detectAgents', null),
    enabled,
    staleTime: 0,
    refetchOnMount: 'always',
    retry: false,
  });
}

/** The agent CLIs the daemon can run, for the add sheet's list of kinds. */
export function useAgentCatalog() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.agentCatalog,
    queryFn: () => client.call('team.agentCatalog', null),
    staleTime: Number.POSITIVE_INFINITY,
  });
}
