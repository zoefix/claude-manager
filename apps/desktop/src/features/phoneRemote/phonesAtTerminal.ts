import { useEffect, useSyncExternalStore } from 'react';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ChatHost, ChatHostFit, ChatHostPhone, DaemonEvent } from '@/ipc/types';
import {
  forgetHost,
  takeEveryHost,
  takeHost,
  usePhonesAtTerminals,
  useTerminalFits,
} from './phoneTerminalStore';

export { usePhonesAtTerminals } from './phoneTerminalStore';

const NONE: readonly ChatHostPhone[] = [];

/** Takes in what the background service says about one host. */
export function applyPhoneTerminalEvent(event: DaemonEvent): void {
  if (event.event === 'chatHost.changed') takeHost(event.data);
  else if (event.event === 'chatHost.removed') forgetHost(event.data.id);
}

/** Every host as `chatHost.list` has them, in place of what was known. */
export function takeHosts(hosts: readonly ChatHost[]): void {
  takeEveryHost(hosts);
}

/**
 * Keeps up with which phones have which terminals open, and at whose size: every host is listed
 * on each connection's snapshot, and `chatHost.changed` and `chatHost.removed` tell the rest.
 * Mounted once, in the main window, so the panes that show it read it at once.
 */
export function useFollowPhoneTerminals(): void {
  const client = useDaemon();
  useEffect(() => {
    let attempt = 0;
    const list = () => {
      const mine = ++attempt;
      client
        .call('chatHost.list', {})
        .then((hosts) => {
          if (mine === attempt) takeHosts(hosts);
        })
        // A background service that can't say keeps what was known; the next snapshot asks again.
        .catch(() => {});
    };
    if (client.connectionState() === 'connected') list();
    const stop = client.subscribe((event) => {
      if (event.event === 'snapshot') list();
      else applyPhoneTerminalEvent(event);
    });
    return () => {
      attempt += 1;
      stop();
    };
  }, [client]);
}

/** The phones looking at this host's terminal now, in the order they opened it. */
export function usePhonesAtTerminal(host: string | null | undefined): readonly ChatHostPhone[] {
  return usePhonesAtTerminals((state) => (host ? (state.byHost[host] ?? NONE) : NONE));
}

/** The phone whose size this host's terminal has now, and that size; null while none has it. */
export function useTerminalFit(host: string | null | undefined): ChatHostFit | null {
  return useTerminalFits((state) => (host ? (state.byHost[host] ?? null) : null));
}

/** The host a chat tab's programs run in, as last heard; `null` before it has one. */
export function useTabHost(tabId: string): string | null {
  return useSyncExternalStore(
    (changed) => onHeldHostChange((tab) => tab === tabId && changed()),
    () => chatHostOf(tabId)?.id ?? null,
  );
}
