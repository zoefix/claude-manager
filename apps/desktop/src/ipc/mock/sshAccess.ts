import { commandOf } from '@/features/accounts/accountStatus';
import type { Methods } from '../methods';
import type { InstanceId, SshAccess } from '../types';
import type { MockInstance } from './fixtures';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';

type Handlers = {
  [M in 'ssh.list' | 'ssh.enable' | 'ssh.disable' | 'ssh.test']: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'];
};

const USERS = ['mark', 'george', 'luke', 'olivia', 'henry', 'grace'];

/**
 * Which accounts this computer's `ssh` may reach, as the daemon reports it. Work starts
 * turned on; Research cannot be: the person's own SSH settings already name `claude4`.
 */
export function sshAccessHandlers(runtime: MockRuntime): Handlers {
  const enabled = new Set<InstanceId>([ids.work]);

  const view = (entry: MockInstance): SshAccess => {
    const alias = commandOf(entry);
    const isEnabled = enabled.has(entry.instance.id);
    const isRunning = entry.status.state.kind === 'running';
    return {
      instanceId: entry.instance.id,
      alias,
      command: `ssh ${alias}`,
      user: USERS[(entry.instance.slot - 1) % USERS.length] ?? 'user',
      enabled: isEnabled,
      state: !isEnabled ? 'disabled' : isRunning ? 'ready' : 'stopped',
    };
  };

  return {
    'ssh.list': () => runtime.state.instances.map(view),
    'ssh.enable': ({ instance }) => {
      const entry = runtime.findInstance(instance);
      if (entry.instance.id === ids.research) {
        const alias = commandOf(entry);
        runtime.fail('ssh_alias_conflict', `${alias} is already a Host`, { alias });
      }
      enabled.add(entry.instance.id);
      return view(entry);
    },
    'ssh.disable': ({ instance }) => {
      const entry = runtime.findInstance(instance);
      enabled.delete(entry.instance.id);
      return view(entry);
    },
    'ssh.test': ({ instance }) => {
      const entry = runtime.findInstance(instance);
      if (!enabled.has(entry.instance.id)) {
        runtime.fail('ssh_access_disabled', 'SSH access is off for this account');
      }
      const isRunning = entry.status.state.kind === 'running';
      return isRunning
        ? { instanceId: entry.instance.id, isReachable: true }
        : {
            instanceId: entry.instance.id,
            isReachable: false,
            detail: `${commandOf(entry)} is not running`,
          };
    },
  };
}
