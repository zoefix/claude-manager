import { type UseMutationOptions, useMutation, useQueryClient } from '@tanstack/react-query';
import { useDaemon } from './DaemonProvider';
import { upsertBy, upsertInstance } from './events';
import type { MethodName, ParamsOf, ResultOf } from './methods';
import { queryKeys } from './queryKeys';
import type {
  AuthStatus,
  FolderView,
  HostAgent,
  InstanceId,
  InstanceView,
  McpServer,
  McpServers,
  Passkey,
  ProxyServer,
  SetMcpEnabled,
  SshServer,
} from './types';

type Options<M extends MethodName> = Omit<
  UseMutationOptions<ResultOf<M>, Error, ParamsOf<M>>,
  'mutationFn'
>;

/** A mutation that calls one daemon method. Errors are `DaemonError`s. */
export function useDaemonMutation<M extends MethodName>(method: M, options: Options<M> = {}) {
  const client = useDaemon();
  return useMutation<ResultOf<M>, Error, ParamsOf<M>>({
    ...options,
    mutationKey: [method],
    mutationFn: (params) => client.call(method, params),
  });
}

/**
 * Answers and events come by ways of their own: an event may already have brought what became of
 * the account after this answer.
 */
function isOutdated(list: readonly InstanceView[] | undefined, { instance }: InstanceView) {
  const shown = list?.find((view) => view.instance.id === instance.id)?.instance;
  if (!shown) return false;
  const later = Date.parse(shown.updatedAt) - Date.parse(instance.updatedAt);
  // A time zone that turns out to be right already is confirmed without a change.
  return later > 0 || (later === 0 && shown.isTimezoneSettled && !instance.isTimezoneSettled);
}

/** What a listed account does comes by events alone: they may be newer than the answer. */
function withShownStatus(list: readonly InstanceView[] | undefined, view: InstanceView) {
  const shown = list?.find(({ instance }) => instance.id === view.instance.id);
  return shown ? { ...view, status: shown.status } : view;
}

/**
 * Mutations that return an entity write it into the cache right away, so a view can
 * navigate to it before the matching event arrives.
 */
export function useInstanceMutation<
  M extends
    | 'instance.create'
    | 'instance.update'
    | 'instance.setAvatar'
    | 'instance.clearAvatar'
    | 'instance.addProvider'
    | 'instance.removeProvider',
>(method: M, options: Options<M> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      const view = result as InstanceView;
      queryClient.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
        isOutdated(list, view) ? list : upsertInstance(list, withShownStatus(list, view)),
      );
      return options.onSuccess?.(result, ...rest);
    },
  });
}

export function useProxyMutation<M extends 'proxy.create' | 'proxy.update'>(
  method: M,
  options: Options<M> = {},
) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData<ProxyServer[]>(queryKeys.proxies, (list) =>
        upsertBy(list, result as ProxyServer, (proxy) => proxy.id),
      );
      return options.onSuccess?.(result, ...rest);
    },
  });
}

export function useFolderMutation<
  M extends
    | 'folder.add'
    | 'folder.setAccess'
    | 'folder.setReadOnly'
    | 'folder.refresh'
    | 'folder.workspace',
>(method: M, options: Options<M> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData<FolderView[]>(queryKeys.folders, (list) =>
        upsertBy(list, result as FolderView, (folder) => folder.id),
      );
      return options.onSuccess?.(result, ...rest);
    },
  });
}

/** What changes or looks again at the places sandboxes are in, each answering the whole list. */
export function useDiskLocationMutation<
  M extends 'diskLocation.recheck' | 'diskLocation.setDefault' | 'diskLocation.relocate',
>(method: M, options: Options<M> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData(queryKeys.diskLocations, result);
      return options.onSuccess?.(result, ...rest);
    },
  });
}

function withAccount(server: McpServer, instance: InstanceId, enabled: boolean): McpServer {
  const others = server.disabledFor.filter((id) => id !== instance);
  return { ...server, disabledFor: enabled ? others : [...others, instance] };
}

/**
 * Turns an MCP server on or off for one account. The list changes at once and goes back if
 * the daemon refuses; `instance` must be the account's id.
 */
export function useSetMcpEnabled(options: { onError?: (error: Error) => void } = {}) {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const write = (server: string, update: (server: McpServer) => McpServer) =>
    queryClient.setQueryData<McpServers>(
      queryKeys.mcp,
      (list) =>
        list && {
          servers: list.servers.map((entry) => (entry.id === server ? update(entry) : entry)),
        },
    );
  return useMutation<McpServer, Error, SetMcpEnabled, { wasEnabled: boolean }>({
    mutationKey: ['mcp.setEnabled'],
    mutationFn: (params) => client.call('mcp.setEnabled', params),
    async onMutate({ server, instance, enabled }) {
      await queryClient.cancelQueries({ queryKey: queryKeys.mcp });
      const current = queryClient
        .getQueryData<McpServers>(queryKeys.mcp)
        ?.servers.find((entry) => entry.id === server);
      const wasEnabled = current ? !current.disabledFor.includes(instance) : !enabled;
      write(server, (entry) => withAccount(entry, instance, enabled));
      return { wasEnabled };
    },
    onError(error, { server, instance }, previous) {
      if (previous) write(server, (entry) => withAccount(entry, instance, previous.wasEnabled));
      options.onError?.(error);
    },
    onSuccess(result) {
      // Another switch of the same server still on its way would flicker back; its answer wins.
      const others = queryClient.isMutating({
        mutationKey: ['mcp.setEnabled'],
        predicate: (mutation) =>
          (mutation.state.variables as SetMcpEnabled | undefined)?.server === result.id,
      });
      if (others <= 1) write(result.id, () => result);
    },
  });
}

/** Adds a server in Claude Manager and lists it at once. */
export function useAddMcpServer(options: Options<'mcp.add'> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('mcp.add', {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData<McpServers>(queryKeys.mcp, (list) => ({
        servers: upsertBy(list?.servers, result, (server) => server.id),
      }));
      return options.onSuccess?.(result, ...rest);
    },
  });
}

export function useRemoveMcpServer(options: Options<'mcp.remove'> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('mcp.remove', {
    ...options,
    onSuccess(result, params, ...rest) {
      queryClient.setQueryData<McpServers>(
        queryKeys.mcp,
        (list) => list && { servers: list.servers.filter((server) => server.id !== params.server) },
      );
      return options.onSuccess?.(result, params, ...rest);
    },
  });
}

/** SSH server changes write the server into the list at once, before the event comes. */
export function useSshServerMutation<
  M extends 'sshServer.add' | 'sshServer.update' | 'sshServer.setAccess' | 'sshServer.installKey',
>(method: M, options: Options<M> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData<SshServer[]>(queryKeys.sshServers, (list) =>
        sortByName(upsertBy(list, result as SshServer, (server) => server.id)),
      );
      return options.onSuccess?.(result, ...rest);
    },
  });
}

export function useRemoveSshServer(options: Options<'sshServer.remove'> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('sshServer.remove', {
    ...options,
    onSuccess(result, params, ...rest) {
      queryClient.setQueryData<SshServer[]>(queryKeys.sshServers, (list) =>
        list?.filter((server) => server.id !== params.server),
      );
      return options.onSuccess?.(result, params, ...rest);
    },
  });
}

function sortByName(list: SshServer[]): SshServer[] {
  return [...list].sort((a, b) =>
    a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true }),
  );
}

/** Ends every account's control of this computer; the status follows at once. */
export function useStopHost(options: Options<'host.stop'> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('host.stop', {
    ...options,
    onSuccess(result, ...rest) {
      void queryClient.invalidateQueries({ queryKey: queryKeys.host });
      return options.onSuccess?.(result, ...rest);
    },
  });
}

/** Adds, changes or checks an agent; the answer replaces it in the list at once. */
export function useAgentMutation<
  M extends 'team.addAgent' | 'team.updateAgent' | 'team.checkAgent',
>(method: M, options: Options<M> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData<HostAgent[]>(queryKeys.hostAgents, (list) =>
        upsertBy(list, result as HostAgent, (agent) => agent.id),
      );
      return options.onSuccess?.(result, ...rest);
    },
  });
}

export function useRemoveAgent(options: Options<'team.removeAgent'> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('team.removeAgent', {
    ...options,
    onSuccess(result, params, ...rest) {
      queryClient.setQueryData<HostAgent[]>(queryKeys.hostAgents, (list) =>
        list?.filter((agent) => agent.id !== params.agent),
      );
      return options.onSuccess?.(result, params, ...rest);
    },
  });
}

/** Methods that answer with the new `Preferences`. */
type PreferencesMethod =
  | 'prefs.update'
  | 'crossAccount.setConsent'
  | 'wallpaper.set'
  | 'wallpaper.clear';

/** Changes preferences; the answer replaces the cached ones at once. */
export function usePreferencesMutation<M extends PreferencesMethod>(
  method: M,
  options: Options<M> = {},
) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData(queryKeys.preferences, result);
      return options.onSuccess?.(result, ...rest);
    },
  });
}

export function useUpdatePreferences(options: Options<'prefs.update'> = {}) {
  return usePreferencesMutation('prefs.update', options);
}

/** Agrees, or takes it back, that the app answers for an organization's accounts. */
export function useSetCrossAccountConsent(options: Options<'crossAccount.setConsent'> = {}) {
  return usePreferencesMutation('crossAccount.setConsent', options);
}

/** Methods that answer with the new `AuthStatus`. */
type AuthMethod =
  | 'auth.register'
  | 'auth.login'
  | 'auth.logout'
  | 'auth.cancelWebSignIn'
  | 'profile.update'
  | 'profile.setAvatar'
  | 'profile.removeAvatar';

/** Signs in, out, or changes the profile; the answer replaces the cached status at once. */
export function useAuthMutation<M extends AuthMethod>(method: M, options: Options<M> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    ...options,
    onSuccess(result, ...rest) {
      queryClient.setQueryData<AuthStatus>(queryKeys.auth, result as AuthStatus);
      return options.onSuccess?.(result, ...rest);
    },
  });
}

/** Removes a passkey; the list drops it at once, without reading it again. */
export function useRemovePasskey(options: Options<'auth.removePasskey'> = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('auth.removePasskey', {
    ...options,
    onSuccess(result, target, ...rest) {
      queryClient.setQueryData<Passkey[]>(queryKeys.passkeys, (list) =>
        list?.filter((passkey) => passkey.id !== target.id),
      );
      return options.onSuccess?.(result, target, ...rest);
    },
  });
}
