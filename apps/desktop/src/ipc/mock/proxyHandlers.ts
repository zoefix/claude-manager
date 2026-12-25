import { commandOf } from '@/features/accounts/accountStatus';
import { isLinkProxy } from '@/features/proxies/proxyLink';
import { behind, directlyBehind } from '@/features/proxies/proxyRoute';
import { credentialsProblem, isValidPort, normalizeHost, proxyNameProblem } from '@/lib/validation';
import type { Methods } from '../methods';
import type {
  DraftProxy,
  NewProxy,
  ProxyCheck,
  ProxyCredentials,
  ProxyId,
  ProxyServer,
  UpdateProxy,
} from '../types';
import type { MockProxy } from './fixtures';
import {
  behaviorAt,
  checkDraft,
  checkProxy,
  isUnreachableHost,
  reportProxyHealth,
} from './proxyChecks';
import { checkFront, findVisibleProxy } from './proxyFronts';
import { type ParsedMockLink, ProxyLinkError, parseMockLink } from './proxyLinks';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

function checkName(runtime: MockRuntime, name: string, except?: string): string {
  const trimmed = name.trim();
  const problem = proxyNameProblem(trimmed);
  if (problem) {
    runtime.fail('invalid_name', `invalid name ${JSON.stringify(trimmed)}`, {
      name: trimmed,
      problem,
    });
  }
  const lower = trimmed.toLowerCase();
  if (
    runtime.state.proxies.some(
      (entry) => entry.proxy.id !== except && entry.proxy.name.toLowerCase() === lower,
    )
  ) {
    runtime.fail('name_taken', `the name "${trimmed}" is already in use`, { name: trimmed });
  }
  return trimmed;
}

function checkHost(runtime: MockRuntime, host: string): string {
  const normalized = normalizeHost(host);
  return normalized ?? runtime.fail('invalid_host', `invalid host ${host}`, { host: host.trim() });
}

function checkPort(runtime: MockRuntime, port: number): number {
  return isValidPort(port) ? port : runtime.fail('invalid_port', 'port out of range');
}

function checkCredentials(runtime: MockRuntime, credentials: ProxyCredentials): ProxyCredentials {
  const problem = credentialsProblem(credentials.username, credentials.password);
  if (problem)
    runtime.fail('invalid_request', `invalid proxy credentials: ${problem}`, { problem });
  return credentials;
}

function readLink(runtime: MockRuntime, link: string): ParsedMockLink {
  try {
    return parseMockLink(link);
  } catch (error) {
    if (error instanceof ProxyLinkError) {
      const { message, reason } = error;
      runtime.fail('proxy_link_invalid', message, reason ? { reason } : undefined);
    }
    throw error;
  }
}

/** A link defines the whole proxy, so the request must leave the address and credentials out. */
function refuseMixedLink(runtime: MockRuntime): never {
  return runtime.fail(
    'invalid_request',
    'a proxy link sets the server and its credentials; leave them out of the request',
  );
}

/** `host:port`, with an IPv6 address in brackets, as the daemon names a draft. */
function authority(host: string, port: number): string {
  return host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`;
}

interface Definition {
  server: Pick<ProxyServer, 'host' | 'port' | 'protocol' | 'detail'>;
  credentials: ProxyCredentials | null;
  link: string | null;
}

function linkDefinition(runtime: MockRuntime, link: string): Definition {
  const { preview, credentials } = readLink(runtime, link);
  if (credentials) checkCredentials(runtime, credentials);
  const { protocol, host, port, detail } = preview;
  return { server: { host, port, protocol, detail }, credentials, link: link.trim() };
}

export function proxyHandlers(runtime: MockRuntime) {
  const saved = () => runtime.state.proxies.map((entry) => entry.proxy);

  /** The accounts whose connections pass this proxy, whichever they use themselves. */
  const accountsOn = (id: string) => {
    const through = behind(id, saved());
    return runtime.state.instances.filter(({ instance }) => through.has(instance.proxyId ?? ''));
  };

  /** Running accounts on the proxy find out how its new settings work. */
  const settle = (id: string) =>
    runtime.schedule(800, () => {
      for (const entry of accountsOn(id)) reportProxyHealth(runtime, entry);
    });

  const list: Handler<'proxy.list'> = () => structuredClone(saved());

  const define = (params: Omit<NewProxy, 'name'>): Definition => {
    if (params.link != null) {
      const hasAddress = (params.host ?? '').trim() !== '' || (params.port ?? 0) !== 0;
      if (hasAddress || params.credentials != null) refuseMixedLink(runtime);
      return linkDefinition(runtime, params.link);
    }
    const host = checkHost(runtime, params.host);
    const port = checkPort(runtime, params.port);
    const credentials = params.credentials ? checkCredentials(runtime, params.credentials) : null;
    return { server: { host, port, protocol: 'socks5', detail: null }, credentials, link: null };
  };

  /** A new proxy with these settings, once it may go through `frontId` first. */
  const entryOf = (name: string, definition: Definition, frontId: ProxyId | null): MockProxy => {
    const { server, credentials, link } = definition;
    const now = runtime.timestamp();
    const behavior = behaviorAt(runtime, server.host);
    const entry: MockProxy = {
      proxy: {
        id: crypto.randomUUID(),
        name,
        ...server,
        hasCredentials: credentials !== null,
        frontId,
        createdAt: now,
        updatedAt: now,
      },
      credentials,
      link,
      behavior: {
        ...behavior,
        country: behavior.country ?? 'JP',
        reachable: !isUnreachableHost(server.host),
      },
    };
    if (frontId !== null) checkFront(runtime, entry);
    return entry;
  };

  const create: Handler<'proxy.create'> = (params: NewProxy) => {
    const name = checkName(runtime, params.name);
    const entry = entryOf(name, define(params), params.front ?? null);
    runtime.state.proxies.push(entry);
    runtime.emit({ event: 'proxy.changed', data: structuredClone(entry.proxy) });
    return structuredClone(entry.proxy);
  };

  const update: Handler<'proxy.update'> = ({
    id,
    patch = {},
    credentials = 'keep',
    front = 'keep',
  }: UpdateProxy) => {
    const entry = runtime.findProxy(id);
    const name = patch.name != null ? checkName(runtime, patch.name, id) : entry.proxy.name;
    let { frontId } = entry.proxy;
    if (front !== 'keep') frontId = front === 'clear' ? null : front.set;
    const changesSocks = patch.host != null || patch.port != null || credentials !== 'keep';
    // Nothing is changed until all of it is known to be right.
    const next: MockProxy = {
      ...entry,
      proxy: { ...entry.proxy, name, frontId, updatedAt: runtime.timestamp() },
    };
    if (patch.link != null) {
      if (changesSocks) refuseMixedLink(runtime);
      const definition = linkDefinition(runtime, patch.link);
      next.credentials = definition.credentials;
      next.link = definition.link;
      next.proxy = {
        ...next.proxy,
        ...definition.server,
        hasCredentials: definition.credentials !== null,
      };
      next.behavior = { ...entry.behavior, reachable: !isUnreachableHost(next.proxy.host) };
    } else if (isLinkProxy(entry.proxy)) {
      if (changesSocks) {
        runtime.fail(
          'invalid_request',
          "this proxy's server and secrets change only with a new link",
        );
      }
    } else {
      const host = patch.host != null ? checkHost(runtime, patch.host) : entry.proxy.host;
      const port = patch.port != null ? checkPort(runtime, patch.port) : entry.proxy.port;
      if (credentials === 'clear') next.credentials = null;
      else if (credentials !== 'keep') {
        next.credentials = checkCredentials(runtime, credentials.set);
      }
      const addressChanged = host !== entry.proxy.host || port !== entry.proxy.port;
      next.link = null;
      next.proxy = { ...next.proxy, host, port, hasCredentials: next.credentials !== null };
      if (addressChanged) {
        next.behavior = { ...entry.behavior, reachable: !isUnreachableHost(host) };
      }
    }
    if (patch.link != null || typeof front === 'object') checkFront(runtime, next);
    Object.assign(entry, next);
    runtime.emit({ event: 'proxy.changed', data: structuredClone(entry.proxy) });
    // Running accounts switch at once; one cut off by unreadable settings is online again.
    for (const instance of accountsOn(id)) {
      if (instance.status.state.kind === 'running' && instance.status.lastError) {
        runtime.setStatus(instance, { lastError: null });
      }
    }
    settle(id);
    return structuredClone(entry.proxy);
  };

  const remove: Handler<'proxy.delete'> = ({ id }) => {
    const entry = runtime.findProxy(id);
    const users = runtime
      .sortedInstances()
      .filter((instance) => instance.instance.proxyId === id)
      .map(commandOf);
    if (users.length > 0) {
      runtime.fail('proxy_in_use', `the proxy is used by ${users.join(', ')}`, {
        proxy: entry.proxy.name,
        accounts: users.join(', '),
      });
    }
    const through = directlyBehind(id, saved()).map((proxy) => proxy.name);
    if (through.length > 0) {
      runtime.fail('proxy_in_use', `${through.length} other proxies go through this one`, {
        proxy: entry.proxy.name,
        proxies: through.join(', '),
      });
    }
    runtime.state.proxies = runtime.state.proxies.filter((other) => other !== entry);
    runtime.emit({ event: 'proxy.removed', data: { id } });
    return null;
  };

  // The company's hidden proxies can be tested too; the result names no address.
  const test: Handler<'proxy.recheck'> = async ({ id, providers }) => {
    runtime.findUsableProxy(id);
    await runtime.sleep(700 + Math.random() * 500);
    return checkProxy(runtime, id, { providers });
  };

  /** What is stored for a proxy, through the front of the draft instead of its own. */
  const testSaved = async (id: ProxyId, params: DraftProxy): Promise<ProxyCheck> => {
    const isTyped = params.host.trim() !== '' || params.port !== 0;
    if (isTyped || params.credentials != null || params.link != null) {
      runtime.fail(
        'invalid_request',
        'a saved proxy is checked with what is stored for it; leave its other settings out',
      );
    }
    const entry = findVisibleProxy(runtime, id);
    const frontId = params.front ?? null;
    checkFront(runtime, { ...entry, proxy: { ...entry.proxy, frontId } });
    await runtime.sleep(700 + Math.random() * 500);
    return checkProxy(runtime, id, { providers: params.providers, frontId });
  };

  const testDraft: Handler<'proxy.testDraft'> = async (params) => {
    if (params.saved != null) return testSaved(params.saved, params);
    const definition = define(params);
    const { host, port } = definition.server;
    const draft = entryOf(authority(host, port), definition, params.front ?? null);
    await runtime.sleep(900 + Math.random() * 500);
    return checkDraft(runtime, draft, params.providers);
  };

  const parseLink: Handler<'proxy.parseLink'> = async ({ link }) => {
    await runtime.sleep(120);
    return readLink(runtime, link).preview;
  };

  return {
    'proxy.list': list,
    'proxy.create': create,
    'proxy.update': update,
    'proxy.delete': remove,
    'proxy.test': test,
    'proxy.recheck': test,
    'proxy.testDraft': testDraft,
    'proxy.parseLink': parseLink,
  };
}
