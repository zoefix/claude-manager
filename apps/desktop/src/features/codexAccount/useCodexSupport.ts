import { useQuery } from '@tanstack/react-query';
import { CONTRACT_PROTOCOL, DESKTOP_CAPABILITIES } from '@/features/claudeChat/viewer/chatContract';
import { chatCalls } from '@/ipc/chat';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useSystemStatus } from '@/ipc/queries';
import type { Capability } from '@/ipc/types';

/** Accounts can have Codex beside Claude. Said only to a window that says it of itself. */
const CODEX: Capability = 'codex';

/**
 * Whether the background service runs Codex. Until it says so, and with one that never does,
 * nothing of Codex is offered anywhere.
 */
export function useCodexSupport(): boolean {
  const client = useDaemon();
  // What it can do changes only with its version, as after an update of the app.
  const version = useSystemStatus().data?.daemonVersion;
  const { data } = useQuery({
    queryKey: ['chatCapabilities', version],
    queryFn: async () => {
      const { capabilities } = await chatCalls(client).hello({
        protocol: CONTRACT_PROTOCOL,
        capabilities: [...new Set([...DESKTOP_CAPABILITIES, CODEX])],
      });
      return capabilities;
    },
    enabled: version !== undefined,
  });
  return data?.includes(CODEX) ?? false;
}
