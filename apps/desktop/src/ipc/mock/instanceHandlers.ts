import { commandOf } from '@/features/accounts/accountStatus';
import {
  instanceNameProblem,
  isValidLocale,
  isValidTimezone,
  RESOURCE_LIMITS,
  TASK_LIMIT,
} from '@/lib/validation';
import { DaemonError } from '../errors';
import type { Methods } from '../methods';
import {
  COLORS,
  type HardwareEdit,
  type HardwareProfile,
  type InstancePatch,
  type InstanceView,
  type NewInstance,
  type PresetSummary,
  type Resources,
  type ResourcesPatch,
  type TaskLimitChange,
} from '../types';
import { chosenOptions } from './claudeOptions';
import { newClaudeVersion, nextClaudeVersion } from './claudeVersion';
import { copyRefusal } from './copyRestriction';
import { disksOf } from './disks';
import { type MockInstance, mockHardware } from './fixtures';
import type { Lifecycle } from './lifecycle';
import { lookAgain } from './region';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** The mock daemon applies edits literally: no catalog, no validation archaeology. */
function applyHardwareEdit(hardware: HardwareProfile, edit: HardwareEdit): HardwareProfile {
  const next = structuredClone(hardware);
  const disk = next.disks[0];
  if (edit.systemSku) next.system.sku = edit.systemSku;
  if (edit.boardAssetTag) next.board.assetTag = edit.boardAssetTag;
  if (edit.biosVersion) next.bios.version = edit.biosVersion;
  if (edit.biosReleaseDate) next.bios.releaseDate = edit.biosReleaseDate;
  if (edit.diskWwn && disk) disk.wwn = edit.diskWwn;
  if (edit.cpuBrand) next.cpu.brand = edit.cpuBrand;
  return next;
}

/** Automatic leaves the field out, as the daemon does. */
function nextTaskLimit(
  runtime: MockRuntime,
  change: TaskLimitChange | null | undefined,
  current: number | undefined,
): number | undefined {
  if (!change) return current;
  if (change.kind === 'auto') return undefined;
  const { value } = change;
  if (!Number.isInteger(value) || value < TASK_LIMIT.min || value > TASK_LIMIT.max) {
    runtime.fail('invalid_request', `taskLimit must be ${TASK_LIMIT.min} to ${TASK_LIMIT.max}`);
  }
  return value;
}

function checkName(runtime: MockRuntime, name: string, except?: string): string {
  const trimmed = name.trim();
  const problem = instanceNameProblem(trimmed);
  if (problem) {
    runtime.fail('invalid_name', `invalid name ${JSON.stringify(trimmed)}: ${problem}`, {
      name: trimmed,
      problem,
    });
  }
  const lower = trimmed.toLowerCase();
  const taken = runtime.state.instances.some(
    (entry) => entry.instance.id !== except && entry.instance.name.toLowerCase() === lower,
  );
  if (taken)
    runtime.fail('name_taken', `the name "${trimmed}" is already in use`, { name: trimmed });
  return trimmed;
}

function applyResources(
  runtime: MockRuntime,
  base: Resources,
  patch: ResourcesPatch | undefined,
  current?: Resources,
): Resources {
  const next: Resources = {
    cpus: patch?.cpus ?? base.cpus,
    memoryMib: patch?.memoryMib ?? base.memoryMib,
    diskGib: patch?.diskGib ?? base.diskGib,
  };
  for (const field of ['cpus', 'memoryMib', 'diskGib'] as const) {
    const { min, max } = RESOURCE_LIMITS[field];
    const value = next[field];
    if (!Number.isInteger(value) || value < min || value > max) {
      runtime.fail('invalid_resources', `${field} must be between ${min} and ${max}`, { field });
    }
  }
  if (current && next.diskGib < current.diskGib) {
    runtime.fail('invalid_resources', 'the disk can only grow', {
      field: 'diskGib',
      currentGib: String(current.diskGib),
    });
  }
  return next;
}

function checkEnvironment(runtime: MockRuntime, timezone?: string | null, locale?: string | null) {
  if (timezone != null && !isValidTimezone(timezone)) {
    runtime.fail('invalid_timezone', `unknown time zone ${timezone}`, { timezone });
  }
  if (locale != null && !isValidLocale(locale)) {
    runtime.fail('invalid_locale', `invalid locale ${locale}`, { locale });
  }
}

/** No account is left with a time zone that nobody chose and no proxy confirmed. */
function failWithoutTimezone(runtime: MockRuntime): never {
  return runtime.fail(
    'invalid_request',
    'an account that does not follow its proxy needs a timezone',
  );
}

/** `removeChats` ends a deleted account's chat hosts and forgets their records. */
export function instanceHandlers(
  runtime: MockRuntime,
  lifecycle: Lifecycle,
  removeChats: (instance: string) => void = () => {},
) {
  const disks = disksOf(runtime);

  const list: Handler<'instance.list'> = () =>
    runtime.sortedInstances().map((entry) => runtime.view(entry));

  const get: Handler<'instance.get'> = ({ instance }) =>
    runtime.view(runtime.findInstance(instance));

  const create: Handler<'instance.create'> = (params: NewInstance): InstanceView => {
    const { state } = runtime;
    const name = checkName(runtime, params.name);
    if (params.proxyId) runtime.findProxy(params.proxyId);
    checkEnvironment(runtime, params.timezone, params.locale);
    const resources = applyResources(runtime, state.preferences.defaultResources, params.resources);
    const claudeVersion = newClaudeVersion(runtime, params.claudeVersion);
    const place = disks.placeForNew(name);
    const slot = state.nextSlot;
    state.nextSlot += 1;
    const now = runtime.timestamp();
    const followProxyRegion = params.followProxyRegion ?? params.timezone == null;
    if (!followProxyRegion && params.timezone == null) failWithoutTimezone(runtime);
    const entry: MockInstance = {
      instance: {
        id: crypto.randomUUID(),
        slot,
        name,
        color: params.color ?? COLORS[(slot - 1) % COLORS.length] ?? 'blue',
        proxyId: params.proxyId ?? null,
        environment: {
          timezone: params.timezone ?? 'UTC',
          locale: params.locale ?? 'en_US.UTF-8',
        },
        followProxyRegion,
        isTimezoneSettled: !followProxyRegion,
        resources,
        hardware: mockHardware(),
        proxyLocationOverride: null,
        // The retired pool is always off; conversation sync is on unless asked otherwise.
        shareSessions: false,
        syncHostSessions: params.syncHostSessions ?? true,
        lanAccess: false,
        buildPlace: 'host',
        engine: 'auto',
        // As the daemon gives every new account: the fullscreen interface for `claudeN`.
        claudeOptions: ['fullscreen'],
        ...(claudeVersion ? { claudeVersion } : {}),
        ...(params.hasCodex ? { hasClaude: params.hasClaude ?? true, hasCodex: true } : {}),
        avatar: null,
        ...place,
        sortOrder: Math.max(0, ...state.instances.map((other) => other.instance.sortOrder)) + 1,
        createdAt: now,
        updatedAt: now,
      },
      status: {
        state: { kind: 'stopped' },
        since: now,
        sessions: 0,
        pendingRestart: false,
        signedInAs: null,
        lastError: null,
        ...(params.hasCodex
          ? { codex: { setup: { kind: 'waiting' }, signIn: { kind: 'unread' } } }
          : {}),
      },
      provisioned: false,
      firstBootDone: false,
    };
    state.instances.push(entry);
    state.diskUsage.set(entry.instance.id, { linux: 1_400_000_000 });
    runtime.emit({ event: 'instance.changed', data: runtime.view(entry) });
    disks.created();
    return runtime.view(entry);
  };

  const update: Handler<'instance.update'> = ({
    id,
    patch,
  }: {
    id: string;
    patch: InstancePatch;
  }) => {
    const entry = runtime.findInstance(id);
    const { instance } = entry;
    const name = patch.name != null ? checkName(runtime, patch.name, instance.id) : instance.name;
    if (patch.proxyId && entry.proxyHidden) {
      runtime.fail('proxy_managed', 'the company manages this account’s proxy');
    }
    if (patch.proxyId) runtime.findProxy(patch.proxyId);
    checkEnvironment(runtime, patch.timezone, patch.locale);
    const resources = patch.resources
      ? applyResources(runtime, instance.resources, patch.resources, instance.resources)
      : instance.resources;
    const proxyLocationOverride =
      patch.proxyLocationOverride?.kind === 'auto'
        ? null
        : patch.proxyLocationOverride?.kind === 'set'
          ? patch.proxyLocationOverride.value
          : instance.proxyLocationOverride;

    const { taskLimit: _taskLimit, claudeVersion: _claudeVersion, ...current } = instance;
    const taskLimit = nextTaskLimit(runtime, patch.taskLimit, instance.taskLimit);
    const claudeVersion = nextClaudeVersion(runtime, patch.claudeVersion, instance.claudeVersion);

    // A time zone or language chosen by hand is the person's own from then on.
    const isChosen = patch.timezone != null || patch.locale != null;
    const followProxyRegion =
      patch.followProxyRegion ?? (isChosen ? false : instance.followProxyRegion);
    // Of an account from an older version, whoever says so knows that it was chosen.
    const isUnknown = instance.followProxyRegion === true && !instance.isTimezoneSettled;
    if (followProxyRegion === false && isUnknown && patch.timezone == null) {
      failWithoutTimezone(runtime);
    }
    const before = followProxyRegion === false && !isChosen ? entry.timezoneBefore : null;
    if (followProxyRegion !== undefined) entry.timezoneBefore = null;
    const proxyId = patch.proxyId ?? instance.proxyId;
    const isNews = proxyId !== instance.proxyId || patch.followProxyRegion === true;

    // Resource and Claude Code version changes remain pending; environment changes apply to
    // Linux at once.
    const needsRestart =
      resources.cpus !== instance.resources.cpus ||
      resources.memoryMib !== instance.resources.memoryMib ||
      resources.diskGib !== instance.resources.diskGib ||
      claudeVersion !== instance.claudeVersion;

    entry.instance = {
      ...current,
      ...(taskLimit === undefined ? {} : { taskLimit }),
      ...(claudeVersion === undefined ? {} : { claudeVersion }),
      name,
      color: patch.color ?? instance.color,
      proxyId,
      environment: {
        timezone: patch.timezone ?? before ?? instance.environment.timezone,
        locale: patch.locale ?? instance.environment.locale,
      },
      ...(followProxyRegion === undefined ? {} : { followProxyRegion }),
      isTimezoneSettled: followProxyRegion === false || (instance.isTimezoneSettled && !isNews),
      resources,
      hardware: patch.hardware
        ? applyHardwareEdit(instance.hardware, patch.hardware)
        : instance.hardware,
      proxyLocationOverride,
      shareSessions: patch.shareSessions ?? instance.shareSessions,
      syncHostSessions: patch.syncHostSessions ?? instance.syncHostSessions,
      lanAccess: patch.lanAccess ?? instance.lanAccess,
      buildPlace: patch.buildPlace ?? instance.buildPlace,
      engine: patch.engine ?? instance.engine,
      claudeOptions:
        patch.claudeOptions != null
          ? chosenOptions(runtime, patch.claudeOptions, instance.claudeOptions)
          : instance.claudeOptions,
      sortOrder: patch.sortOrder ?? instance.sortOrder,
    };
    const active = ['starting', 'running'].includes(entry.status.state.kind);
    if (needsRestart && active) entry.status = { ...entry.status, pendingRestart: true };
    runtime.instanceChanged(entry);
    if (isNews && followProxyRegion !== false) lookAgain(runtime, entry);
    return runtime.view(entry);
  };

  const remove: Handler<'instance.delete'> = async ({ id, confirm, deleteProxy }) => {
    const entry = runtime.findInstance(id);
    const expected = commandOf(entry);
    if (confirm !== expected) {
      runtime.fail('confirmation_mismatch', 'the confirmation does not match', { expected });
    }
    disks.refuseWhileMoving(entry);
    await lifecycle.stop(entry, true);
    runtime.setStatus(entry, { state: { kind: 'deleting' } });
    await runtime.sleep(700);
    const { state } = runtime;
    removeChats(entry.instance.id);
    state.instances = state.instances.filter((other) => other !== entry);
    disks.deleted(entry);
    state.diskUsage.delete(entry.instance.id);
    state.avatars.delete(entry.instance.id);
    // Its own folder stays shared as an ordinary folder, and its files stay.
    state.workspaces.delete(entry.instance.id);
    for (const folder of state.folders) {
      const isOwn = folder.workspaceOf === entry.instance.id;
      if (isOwn) delete folder.workspaceOf;
      if (isOwn || folder.instances.includes(entry.instance.id)) {
        folder.instances = folder.instances.filter((other) => other !== entry.instance.id);
        folder.readOnly = folder.readOnly.filter((other) => other !== entry.instance.id);
        runtime.emit({ event: 'folder.changed', data: structuredClone(folder) });
      }
    }
    const proxyId = entry.instance.proxyId;
    const proxyUnused =
      proxyId !== null &&
      !state.instances.some((other) => other.instance.proxyId === proxyId) &&
      !state.proxies.some((other) => other.proxy.frontId === proxyId);
    // The company's proxy goes with its account, quietly: it was never on the list.
    if (entry.proxyHidden) {
      if (proxyUnused) {
        state.hiddenProxies = state.hiddenProxies.filter((proxy) => proxy.proxy.id !== proxyId);
      }
    } else if (deleteProxy && proxyUnused) {
      state.proxies = state.proxies.filter((proxy) => proxy.proxy.id !== proxyId);
      runtime.emit({ event: 'proxy.removed', data: { id: proxyId } });
    }
    runtime.emit({ event: 'instance.removed', data: { id: entry.instance.id } });
    return null;
  };

  /**
   * Whoever asks, an imported copy of a company seat stays stopped, and so does an account whose
   * sandbox moves or can't be reached.
   */
  const refuseStart = (entry: MockInstance) => {
    const refusal = copyRefusal(entry) ?? disks.startRefusal(entry);
    if (refusal) throw new DaemonError(refusal);
  };

  const start: Handler<'instance.start'> = async ({ instance, wait }) => {
    const entry = runtime.findInstance(instance);
    refuseStart(entry);
    const settled = lifecycle.start(entry);
    if (wait) return settled;
    await runtime.sleep(0);
    return structuredClone(entry.status);
  };

  const stop: Handler<'instance.stop'> = async ({ instance, force = false }) =>
    lifecycle.stop(runtime.findInstance(instance), force);

  const restart: Handler<'instance.restart'> = async ({ instance, wait }) => {
    const entry = runtime.findInstance(instance);
    refuseStart(entry);
    const settled = lifecycle.restart(entry);
    if (wait) return settled;
    await runtime.sleep(50);
    return structuredClone(entry.status);
  };

  const stopAll: Handler<'instance.stopAll'> = async ({ force = false }) => {
    await Promise.all(runtime.state.instances.map((entry) => lifecycle.stop(entry, force)));
    return null;
  };

  const sessions: Handler<'instance.sessions'> = ({ instance }) => {
    const entry = runtime.findInstance(instance);
    return structuredClone(
      runtime.state.sessions.filter((session) => session.instance === entry.instance.id),
    );
  };

  const presets: Handler<'hardware.presets'> = (): PresetSummary[] => [
    {
      id: 'mock-b650e',
      label: 'Mock B650E · Ryzen 7 7800X3D',
      arch: 'x86_64',
      cpu: 'AMD Ryzen 7 7800X3D 8-Core Processor · 8 cores / 16 threads',
      board: 'Mock Industries MOCK-B650E',
      bios: 'Mock Firmware Inc. 2613',
      memory: '2 × 16 GB DDR5-6000',
      disk: 'Mock NVMe 1TB 1863 GiB',
      gpu: 'Mock Graphics MOCK RTX',
      display: 'Mock Display 27 AOC',
    },
    {
      id: 'mock-b760-i7',
      label: 'Mock B760 · Core i7-14700KF',
      arch: 'aarch64',
      cpu: 'Intel(R) Core(TM) i7-14700KF · 20 cores / 28 threads',
      board: 'Mock Industries MOCK-B760',
      bios: 'Mock Firmware Inc. 7D96vAK',
      memory: '2 × 16 GB DDR5-6000',
      disk: 'Mock NVMe 2TB 1863 GiB',
      gpu: 'Mock Graphics MOCK RTX SUPER',
      display: 'Mock Display 32 SAM',
    },
  ];

  return {
    'hardware.presets': presets,
    'instance.list': list,
    'instance.get': get,
    'instance.create': create,
    'instance.update': update,
    'instance.delete': remove,
    'instance.start': start,
    'instance.stop': stop,
    'instance.restart': restart,
    'instance.stopAll': stopAll,
    'instance.sessions': sessions,
  };
}
