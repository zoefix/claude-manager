import { commandOf } from '@/features/accounts/accountStatus';
import { apiError, DaemonError } from '../errors';
import type { Methods } from '../methods';
import type { PortForward } from '../types';
import type { MockRuntime } from './runtime';

type Handlers = {
  [M in 'port.list' | 'port.interfaces' | 'port.add' | 'port.update' | 'port.remove']: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'];
};

export function portHandlers(runtime: MockRuntime): Handlers {
  const rules: PortForward[] = [];
  const validate = (address: string, host: number, guest: number, except?: string) => {
    if (
      !['127.0.0.1', '192.168.1.20'].includes(address) ||
      ![host, guest].every((value) => Number.isInteger(value) && value >= 1 && value <= 65535)
    ) {
      throw new DaemonError(apiError('invalid_request', 'invalid TCP listener'));
    }
    if (
      rules.some(
        (rule) => rule.id !== except && rule.bindAddress === address && rule.hostPort === host,
      )
    ) {
      throw new DaemonError(apiError('invalid_request', 'port is already used by another rule'));
    }
  };
  const current = (rule: PortForward): PortForward => ({
    ...rule,
    state: !rule.enabled
      ? 'disabled'
      : runtime.state.instances.find((view) => view.instance.id === rule.instanceId)?.status.state
            .kind === 'running'
        ? 'listening'
        : 'stopped',
  });
  return {
    'port.interfaces': () => [{ name: 'Wi-Fi', address: '192.168.1.20' }],
    'port.list': () =>
      rules
        .filter((rule) =>
          runtime.state.instances.some((view) => view.instance.id === rule.instanceId),
        )
        .map(current),
    'port.add': (params) => {
      const owner = runtime.findInstance(params.instance);
      validate(params.bindAddress, params.hostPort, params.guestPort);
      const rule: PortForward = {
        id: crypto.randomUUID(),
        instanceId: owner.instance.id,
        accountName: owner.instance.name,
        accountCommand: commandOf(owner),
        bindAddress: params.bindAddress,
        hostPort: params.hostPort,
        guestPort: params.guestPort,
        enabled: params.enabled,
        state: 'stopped',
        error: null,
      };
      rules.push(rule);
      return current(rule);
    },
    'port.update': (params) => {
      validate(params.bindAddress, params.hostPort, params.guestPort, params.id);
      const rule = rules.find((entry) => entry.id === params.id);
      if (!rule) throw new DaemonError(apiError('invalid_request', 'unknown port rule'));
      Object.assign(rule, params);
      return current(rule);
    },
    'port.remove': ({ id }) => {
      const index = rules.findIndex((rule) => rule.id === id);
      if (index >= 0) rules.splice(index, 1);
      return null;
    },
  };
}
