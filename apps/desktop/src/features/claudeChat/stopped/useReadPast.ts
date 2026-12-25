import { useEffect, useLayoutEffect } from 'react';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceView } from '@/ipc/types';
import { endedSession } from '../ownSession';
import { isReadAnytime } from '../provider';
import { reachPast } from '../viewer/daemonWatch';
import { showPast } from '../viewer/pastView';

/** The conversation to read in the tab: not one that runs, here or in the window that has it. */
function pastOfTab(tab: TerminalTab): string | null {
  const isOver = tab.phase === 'exited' && tab.held?.kind !== 'takenOver';
  return isOver && isReadAnytime(tab.provider) ? endedSession(tab) : null;
}

/**
 * Reads what was said in the tab's conversation once it is over, where its agent's can be read at
 * any time. No account is started for it: while it is stopped, what this computer kept is there,
 * and the rest once the account runs.
 */
export function useReadPast(tab: TerminalTab, view: InstanceView): void {
  const client = useDaemon();
  const { id, cwd } = tab;
  const instance = view.instance.id;
  const session = pastOfTab(tab);
  const isUp = view.status.state.kind === 'running';
  // Before the tab is drawn: with nothing on its way, it would say only that it ended.
  useLayoutEffect(() => {
    if (session !== null) showPast(id, client, { instance, session }, cwd);
  }, [id, client, instance, session, cwd]);
  useEffect(() => {
    if (session !== null && isUp) reachPast(id);
  }, [id, session, isUp]);
}
