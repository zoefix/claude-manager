// `chatHost.list`, `create`, `update`, `end` and the pictures' calls of the mock's chat hosts.
import { commandOf } from '@/features/accounts/accountStatus';
import { defaultProvider } from '@/features/claudeChat/provider';
import type { MethodName } from '../methods';
import type { ChatRecord, Provider } from '../types';
import { checkRecord, imageType, MAX_CHAT_HOSTS } from './chatHostLimits';
import { hostState, hostView, type MockHost, newHost } from './chatHostModel';
import { requireProvider } from './chats/codexStart';
import { isLabelled } from './conversations';
import { sharedFolderFor } from './folderHandlers';
import type { MockRuntime } from './runtime';

type AnyHandler = (params: unknown) => unknown;

export interface HostTable {
  hosts: Map<string, MockHost>;
  appVersion(): string;
  find(id: string): MockHost;
  changed(host: MockHost): void;
  /** Ends the host's programs and the conversation it ran, before it goes. */
  end(host: MockHost): void;
}

export function chatHostHandlers(
  runtime: MockRuntime,
  table: HostTable,
): Partial<Record<MethodName, AnyHandler>> {
  const checked = (record: unknown): ChatRecord => {
    const problem = checkRecord(record);
    if (problem) runtime.fail('invalid_request', problem);
    return structuredClone(record as ChatRecord);
  };
  return {
    'chatHost.list': (params) => {
      const { instance } = params as { instance?: string };
      const id = instance === undefined ? null : runtime.findInstance(instance).instance.id;
      return [...table.hosts.values()]
        .filter((host) => id === null || host.instance === id)
        .map((host) => ({
          ...hostView(host),
          ...(host.isBlank && !isLabelled(runtime, host.chat) ? { isBlank: true } : {}),
        }));
    },
    'chatHost.create': (params) => {
      const { instance, cwd, record, provider } = params as {
        instance: string;
        cwd: string;
        record: unknown;
        provider?: Provider;
      };
      const entry = runtime.findInstance(instance);
      const own = provider ?? defaultProvider(entry.instance);
      requireProvider(runtime, entry.instance, own);
      if (!sharedFolderFor(runtime, entry.instance.id, cwd)) {
        return runtime.fail('folder_not_shared', `${cwd} is not shared with the account`, {
          path: cwd,
          account: commandOf(entry),
        });
      }
      // Ended hosts stay for their tabs to go on from, but hold no place.
      const live = [...table.hosts.values()].filter((host) => hostState(host).kind === 'live');
      if (live.length >= MAX_CHAT_HOSTS) {
        return runtime.fail('chat_limit_reached', 'as many chats run as can at once', {
          limit: String(MAX_CHAT_HOSTS),
        });
      }
      const host = newHost(entry.instance.id, cwd, checked(record), table.appVersion(), own);
      table.hosts.set(host.id, host);
      table.changed(host);
      return hostView(host);
    },
    'chatHost.update': (params) => {
      const {
        host: id,
        record,
        revision,
      } = params as {
        host: string;
        record: unknown;
        revision: number;
      };
      const host = table.find(id);
      if (host.revision !== revision) {
        return runtime.fail('conflict', 'the record changed meanwhile', {
          revision: String(host.revision),
        });
      }
      host.record = checked(record);
      host.revision += 1;
      table.changed(host);
      return hostView(host);
    },
    'chatHost.end': (params) => {
      const host = table.find((params as { host: string }).host);
      table.end(host);
      table.hosts.delete(host.id);
      runtime.emit({ event: 'chatHost.removed', data: { id: host.id } });
      return null;
    },
    'chatHost.putImage': (params) => {
      const { host, data } = params as { host: string; data: string };
      const mediaType = imageType(data);
      if (!mediaType) return runtime.fail('invalid_request', 'not a picture');
      const total = [...table.hosts.values()].reduce((sum, other) => sum + other.images.bytes, 0);
      const added = table.find(host).images.put(data, mediaType, total);
      return added ?? runtime.fail('invalid_request', 'too many pictures');
    },
    'chatHost.image': (params) => {
      const { host, image } = params as { host: string; image: string };
      const kept = table.find(host).images.get(image);
      return kept ?? runtime.fail('not_found', `image ${image} was not found`);
    },
    'chatHost.dropImage': (params) => {
      const { host, image } = params as { host: string; image: string };
      table.find(host).images.drop(image);
      return null;
    },
  };
}
