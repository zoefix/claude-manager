import type { QueryClient } from '@tanstack/react-query';
import { hydrateBrowsers, saveBrowserStatus } from './browser';
import { applyCrewEvent, invalidateCrew } from './crewEvents';
import { forgetProxyReport } from './proxyChecks';
import { queryKeys } from './queryKeys';
import { readTraffic, type TrafficReading } from './traffic';
import type {
  AuthStatus,
  ClaudeFeedbackSummary,
  ComponentInfo,
  DaemonEvent,
  DeliveryUpdate,
  DesktopWanted,
  EngineAuthorization,
  FolderView,
  InstanceId,
  InstanceView,
  LoginRequest,
  Progress,
  ProxyHealth,
  ProxyServer,
  SessionInfo,
} from './types';

// Events carry whole entities; repeated events are idempotent, and delivery order matters.

export function upsertBy<T>(
  list: readonly T[] | undefined,
  item: T,
  key: (item: T) => string,
): T[] {
  const items = list ?? [];
  const id = key(item);
  const index = items.findIndex((existing) => key(existing) === id);
  if (index === -1) return [...items, item];
  const next = items.slice();
  next[index] = item;
  return next;
}

export function removeBy<T>(
  list: readonly T[] | undefined,
  id: string,
  key: (item: T) => string,
): T[] {
  return (list ?? []).filter((item) => key(item) !== id);
}

export function sortInstances(list: readonly InstanceView[]): InstanceView[] {
  return [...list].sort(
    (a, b) => a.instance.sortOrder - b.instance.sortOrder || a.instance.slot - b.instance.slot,
  );
}

export function upsertInstance(list: readonly InstanceView[] | undefined, view: InstanceView) {
  return sortInstances(upsertBy(list, view, (item) => item.instance.id));
}

export function applyStatus(
  list: InstanceView[] | undefined,
  instance: InstanceId,
  status: InstanceView['status'],
): InstanceView[] | undefined {
  if (!list?.some((view) => view.instance.id === instance)) return list;
  return list.map((view) => (view.instance.id === instance ? { ...view, status } : view));
}

/** How an account's connections through its proxy go, from `proxy.health`. */
export function applyProxyHealth(
  list: InstanceView[] | undefined,
  instance: InstanceId,
  health: ProxyHealth,
): InstanceView[] | undefined {
  const view = list?.find((candidate) => candidate.instance.id === instance);
  if (!view || view.status.proxyHealth === health) return list;
  return applyStatus(list, instance, { ...view.status, proxyHealth: health });
}

/** Whether a changed proxy now leads somewhere else, so what a check found is outdated. */
function leadsElsewhere(before: ProxyServer | undefined, after: ProxyServer): boolean {
  return (
    before !== undefined &&
    (before.host !== after.host ||
      before.port !== after.port ||
      before.hasCredentials !== after.hasCredentials ||
      before.updatedAt !== after.updatedAt)
  );
}

export type ProgressMap = Record<InstanceId, Progress>;

/** Deliveries still downloading or importing, by delivery id; finished ones leave. */
export type DeliveryMap = Record<string, DeliveryUpdate>;

/** A delivery keeps its place while it advances, so rows showing them don't swap around. */
export function applyDelivery(map: DeliveryMap | undefined, update: DeliveryUpdate): DeliveryMap {
  const inFlight = update.state === 'downloading' || update.state === 'importing';
  if (inFlight) return { ...map, [update.id]: update };
  const { [update.id]: _finished, ...rest } = map ?? {};
  return rest;
}

/**
 * The accounts whose Chrome the window offers to open: only what programs in Linux asked for.
 * What the person asked for the shell opens by itself, so it ends the offer.
 */
export function applyChromeWant(
  offers: readonly InstanceId[] | undefined,
  wanted: DesktopWanted,
): InstanceId[] {
  const rest = (offers ?? []).filter((instance) => instance !== wanted.instance);
  if (wanted.app !== 'chrome') return offers ? [...offers] : [];
  return wanted.fromGuest ? [...rest, wanted.instance] : rest;
}

/** Writes one daemon event into the query cache. */
export function applyEvent(client: QueryClient, event: DaemonEvent): void {
  const instances = client.getQueryData<InstanceView[]>(queryKeys.instances);
  const replacesInstances =
    event.event === 'snapshot' ||
    (instances !== undefined &&
      (event.event === 'instance.changed' ||
        event.event === 'instance.removed' ||
        ((event.event === 'instance.status' || event.event === 'proxy.health') &&
          instances.some((view) => view.instance.id === event.data.instance))));
  if (replacesInstances) {
    // The RPC itself cannot be cancelled; its older answer must not replace this event.
    void client.cancelQueries({ queryKey: queryKeys.instances, exact: true }, { revert: false });
  }
  switch (event.event) {
    case 'snapshot': {
      const { data } = event;
      client.setQueryData(queryKeys.instances, sortInstances(data.instances));
      client.setQueryData(queryKeys.proxies, data.proxies);
      client.setQueryData(queryKeys.folders, data.folders);
      client.setQueryData(queryKeys.preferences, data.preferences);
      client.setQueryData(queryKeys.system, data.system);
      client.setQueryData(queryKeys.components, data.components);
      client.setQueryData(queryKeys.logins, data.logins);
      client.setQueryData(queryKeys.authorizations, data.authorizations ?? []);
      client.setQueryData(queryKeys.guestBrowser, data.guestBrowser ?? false);
      client.setQueryData(
        queryKeys.chromeOffers,
        (data.desktopWanted ?? []).reduce<InstanceId[]>(applyChromeWant, []),
      );
      hydrateBrowsers(client, data.instances, data.browsers ?? []);
      client.setQueryData<ProgressMap>(queryKeys.progress, {});
      // A delivery still under way reports again; one that ended while disconnected must not linger.
      client.setQueryData<DeliveryMap>(queryKeys.deliveries, {});
      client.setQueriesData<TrafficReading | null>({ queryKey: queryKeys.trafficRoot }, null);
      client.removeQueries({ queryKey: queryKeys.usageRoot });
      // Anything not in the snapshot may have changed while disconnected.
      void client.invalidateQueries({ queryKey: queryKeys.sessionsRoot });
      void client.invalidateQueries({ queryKey: queryKeys.shortcuts });
      void client.invalidateQueries({ queryKey: queryKeys.auth });
      void client.invalidateQueries({ queryKey: queryKeys.update });
      void client.invalidateQueries({ queryKey: queryKeys.hostAgents });
      void client.invalidateQueries({ queryKey: queryKeys.sshServers });
      void client.invalidateQueries({ queryKey: queryKeys.conversationLabelsRoot });
      void client.invalidateQueries({ queryKey: queryKeys.sharePages });
      invalidateCrew(client);
      return;
    }
    case 'instance.changed':
      client.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
        upsertInstance(list, event.data),
      );
      return;
    case 'instance.removed':
      client.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
        removeBy(list, event.data.id, (view) => view.instance.id),
      );
      client.removeQueries({ queryKey: queryKeys.sessions(event.data.id) });
      client.removeQueries({ queryKey: queryKeys.traffic(event.data.id) });
      client.removeQueries({ queryKey: queryKeys.usage(event.data.id) });
      client.removeQueries({ queryKey: queryKeys.browser(event.data.id) });
      client.removeQueries({ queryKey: queryKeys.instanceAvatarRoot(event.data.id) });
      client.removeQueries({ queryKey: queryKeys.conversationIndex(event.data.id) });
      client.setQueryData<InstanceId[]>(queryKeys.chromeOffers, (offers) =>
        offers?.filter((instance) => instance !== event.data.id),
      );
      return;
    case 'browser.status': {
      const instances = client.getQueryData<InstanceView[]>(queryKeys.instances);
      if (instances && !instances.some((view) => view.instance.id === event.data.instance)) return;
      saveBrowserStatus(client, event.data);
      return;
    }
    case 'instance.status': {
      const { instance, status } = event.data;
      client.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
        applyStatus(list, instance, status),
      );
      // Traffic belongs to a run: it goes as soon as the account stops running.
      if (status.state.kind !== 'running' && client.getQueryData(queryKeys.traffic(instance))) {
        client.setQueryData(queryKeys.traffic(instance), null);
      }
      // So are the meters' lines; the next run starts them afresh.
      if (status.state.kind !== 'running') {
        client.removeQueries({ queryKey: queryKeys.usage(instance) });
      }
      if (status.state.kind !== 'starting') {
        client.setQueryData<ProgressMap>(queryKeys.progress, (map) => {
          if (!map?.[instance]) return map;
          const { [instance]: _finished, ...rest } = map;
          return rest;
        });
      }
      return;
    }
    case 'instance.progress':
      client.setQueryData<ProgressMap>(queryKeys.progress, (map) => ({
        ...map,
        [event.data.instance]: event.data,
      }));
      return;
    case 'instance.traffic': {
      const { instance } = event.data;
      const view = client
        .getQueryData<InstanceView[]>(queryKeys.instances)
        ?.find((candidate) => candidate.instance.id === instance);
      // The closing zero sample, or one that crossed the stop: nothing to show.
      if (view && view.status.state.kind !== 'running') return;
      client.setQueryData<TrafficReading | null>(queryKeys.traffic(instance), (previous) =>
        readTraffic(previous, event.data),
      );
      return;
    }
    case 'session.opened':
      client.setQueryData<SessionInfo[]>(queryKeys.sessions(event.data.instance), (list) =>
        upsertBy(list, event.data, (session) => session.id),
      );
      return;
    case 'session.closed':
      client.setQueryData<SessionInfo[]>(queryKeys.sessions(event.data.instance), (list) =>
        removeBy(list, event.data.session, (session) => session.id),
      );
      return;
    case 'proxy.changed': {
      const before = client
        .getQueryData<ProxyServer[]>(queryKeys.proxies)
        ?.find((proxy) => proxy.id === event.data.id);
      if (leadsElsewhere(before, event.data)) forgetProxyReport(client, event.data.id);
      client.setQueryData<ProxyServer[]>(queryKeys.proxies, (list) =>
        upsertBy(list, event.data, (proxy) => proxy.id),
      );
      return;
    }
    case 'proxy.removed':
      client.setQueryData<ProxyServer[]>(queryKeys.proxies, (list) =>
        removeBy(list, event.data.id, (proxy) => proxy.id),
      );
      forgetProxyReport(client, event.data.id);
      return;
    case 'proxy.health':
      client.setQueryData<InstanceView[]>(queryKeys.instances, (list) =>
        applyProxyHealth(list, event.data.instance, event.data.health),
      );
      return;
    case 'folder.changed':
      client.setQueryData<FolderView[]>(queryKeys.folders, (list) =>
        upsertBy(list, event.data, (folder) => folder.id),
      );
      return;
    case 'folder.removed':
      client.setQueryData<FolderView[]>(queryKeys.folders, (list) =>
        removeBy(list, event.data.id, (folder) => folder.id),
      );
      return;
    case 'prefs.changed':
      client.setQueryData(queryKeys.preferences, event.data);
      return;
    case 'component.changed':
      client.setQueryData<ComponentInfo[]>(queryKeys.components, (list) =>
        upsertBy(list, event.data, (component) => component.id),
      );
      return;
    case 'login.requested':
      client.setQueryData<LoginRequest[]>(queryKeys.logins, (list) =>
        upsertBy(list, event.data, (login) => login.requestId),
      );
      return;
    case 'login.finished':
      client.setQueryData<LoginRequest[]>(queryKeys.logins, (list) =>
        removeBy(list, event.data.requestId, (login) => login.requestId),
      );
      return;
    case 'engine.authorization':
      client.setQueryData<EngineAuthorization[]>(queryKeys.authorizations, (list) =>
        upsertBy(list, event.data, (authorization) => authorization.id),
      );
      return;
    case 'browser.guest':
      // The word of it comes from useGuestBrowserToasts.
      client.setQueryData(queryKeys.guestBrowser, event.data.isActive);
      // Turned off, nothing waits for Chrome any more.
      if (!event.data.isActive) client.setQueryData<InstanceId[]>(queryKeys.chromeOffers, []);
      return;
    case 'desktop.wanted':
      // The offer itself is useChromeOffers'; the shell opens what the person asked for.
      client.setQueryData<InstanceId[]>(queryKeys.chromeOffers, (offers) =>
        applyChromeWant(offers, event.data),
      );
      return;
    case 'notice':
      // The guard's list changed; DaemonProvider turns the notice itself into a toast.
      if (event.data.code.startsWith('git_')) {
        void client.invalidateQueries({ queryKey: queryKeys.guard });
      }
      return;
    case 'update.changed':
      client.setQueryData(queryKeys.update, event.data);
      return;
    case 'auth.changed': {
      const before = client.getQueryData<AuthStatus>(queryKeys.auth)?.user?.id;
      client.setQueryData(queryKeys.auth, event.data);
      // The pages belong to whoever is signed in; passkeys and linked accounts too, and they
      // must not show for a moment under someone else's name.
      if (before !== event.data.user?.id) {
        void client.invalidateQueries({ queryKey: queryKeys.sharePages });
        client.removeQueries({ queryKey: queryKeys.passkeys });
        client.removeQueries({ queryKey: queryKeys.identities });
      }
      return;
    }
    case 'team.agents':
      client.setQueryData(queryKeys.hostAgents, event.data);
      return;
    case 'conversations.labels':
      // The whole list: an answer still on its way must not put an older one back.
      void client.cancelQueries(
        { queryKey: queryKeys.conversationLabels(event.data.instance) },
        { revert: false },
      );
      client.setQueryData(queryKeys.conversationLabels(event.data.instance), event.data);
      return;
    case 'conversations.indexChanged':
      void client.invalidateQueries({ queryKey: queryKeys.conversationIndex(event.data.instance) });
      return;
    case 'crew.project':
    case 'crew.projectRemoved':
    case 'crew.handbook':
    case 'crew.workers':
    case 'crew.goal':
    case 'crew.task':
    case 'crew.lineup':
    case 'crew.pauseState':
    case 'crew.watch':
    case 'crew.job':
    case 'crew.inbox':
    case 'crew.board':
      applyCrewEvent(client, event);
      return;
    case 'crew.taskEvents':
      // Not cache state: a task's live transcript keeps its own store while someone follows it
      // (features/crew/live), fed through DaemonProvider's listeners.
      return;
    case 'sshServer.changed':
      // The whole list: an answer still on its way must not put an older one back.
      void client.cancelQueries({ queryKey: queryKeys.sshServers }, { revert: false });
      client.setQueryData(queryKeys.sshServers, event.data);
      return;
    case 'delivery.changed':
      // The outcome itself becomes a toast in useDeliveryToasts.
      client.setQueryData<DeliveryMap>(queryKeys.deliveries, (map) =>
        applyDelivery(map, event.data),
      );
      return;
    case 'feedback.progress':
      // Not cache state: the report form follows its own draft.
      return;
    case 'account.archive.progress':
      // Not cache state: the export or import sheet follows its own operation.
      return;
    case 'feedback.claudeSent':
      // The toast itself comes from useClaudeReportToasts.
      client.setQueryData<ClaudeFeedbackSummary[]>(queryKeys.claudeFeedback, (list) =>
        list ? [event.data, ...list.filter((report) => report.id !== event.data.id)] : list,
      );
      return;
    case 'sharePage.changed':
      // The event carries nothing: the list and its allowance are read again.
      void client.invalidateQueries({ queryKey: queryKeys.sharePages });
      return;
    case 'daemon.stopping':
      // Not cache state; DaemonProvider turns this into a banner.
      return;
    default:
      // Events of the collaboration before crews, which nothing draws any more.
      return;
  }
}
