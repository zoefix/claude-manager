// Whether the conversation in a host still runs: its terminal's program does or, where it has no
// terminal, the daemon's link with its agent, which is made again by itself when it fails.
import { hasTerminal } from '@/features/claudeChat/provider';
import type { ChatHost } from '@/ipc/types';
import { isRoleRunning } from './chatHosts';

export function isConversationRunning(host: ChatHost): boolean {
  if (hasTerminal(host.provider)) return isRoleRunning(host.terminal);
  if (host.state.kind !== 'live') return false;
  return isRoleRunning(host.bridge) || host.recovery?.state === 'rebuilding';
}
