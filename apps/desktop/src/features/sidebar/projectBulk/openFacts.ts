// What opening a folder's conversations goes by, read from the window's stores and asked of the
// background service.
import { accountTabHolding } from '@/features/claudeChat/history/historyActions';
import type { OpenPlace } from '@/features/claudeChat/history/InUseDialog';
import { endedSession } from '@/features/claudeChat/ownSession';
import { sharesConversations } from '@/features/claudeChat/provider';
import { isRecordGone } from '@/features/claudeChat/recovery/goneRecords';
import { runsConversation } from '@/features/claudeChat/viewer/daemonJoin';
import { openPlacesFor } from '@/features/continueInDesktop/goneToDesktop';
import { moveOf } from '@/features/continueInDesktop/moves';
import type { DaemonClient } from '@/ipc/client';
import type { InstanceId } from '@/ipc/types';
import { rowProvider } from '../rowProvider';
import type { Candidate, OpenFacts, OpenPlan } from './bulkRules';

/** How many conversations are asked about at a time. */
const AT_ONCE = 6;
/** All of them together: past this, the rest count as open nowhere, as a single one does. */
export const ALL_WITHIN_MS = 8_000;

export function openFactsOf(instance: InstanceId, slot: number): OpenFacts {
  return {
    sessionOf: (node) => (node.tab ? endedSession(node.tab) : null) ?? node.session,
    isHeld: (session) => accountTabHolding(slot, session) !== null,
    isOutOfReach: (node, session) =>
      (node.tab !== null && isRecordGone(node.tab)) ||
      moveOf(instance, session)?.step.kind === 'handing',
  };
}

/**
 * Sorts the conversations by whether they are open somewhere else. One the background service
 * runs with no tab here, a phone's or a plugin's, is open already and left out.
 */
export async function planOpening(
  client: Pick<DaemonClient, 'call'>,
  instance: InstanceId,
  candidates: readonly Candidate[],
): Promise<OpenPlan> {
  const hosts = await client.call('chatHost.list', { instance }).catch(() => []);
  const runs = ({ node, session }: Candidate) =>
    node.tab === null &&
    hosts.some((host) => host.instance === instance && runsConversation(host, session));
  const asked = candidates.filter((candidate) => !runs(candidate));

  const places = new Map<string, readonly OpenPlace[]>();
  const queue = asked.filter(({ node }) => !sharesConversations(rowProvider(node)));
  const ask = async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const { node, session } = next;
      places.set(session, await openPlacesFor(client, instance, session, node.tab));
    }
  };
  let timer: number | undefined;
  const late = new Promise<void>((resolve) => {
    timer = window.setTimeout(resolve, ALL_WITHIN_MS);
  });
  await Promise.race([Promise.all(Array.from({ length: AT_ONCE }, ask)), late]);
  window.clearTimeout(timer);
  queue.length = 0;

  const found = asked.map((candidate) => ({
    ...candidate,
    places: places.get(candidate.session) ?? [],
  }));
  return {
    free: found.filter((one) => one.places.length === 0),
    elsewhere: found.filter((one) => one.places.length > 0),
  };
}
