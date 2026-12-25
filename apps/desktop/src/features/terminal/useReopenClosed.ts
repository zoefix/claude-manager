// ⇧⌘T, the ＋ menu's item and the menu bar's: the conversation the person closed last is taken up
// again as pressing its row in the list does, and the next time the one closed before it.
import { useEffect, useMemo, useRef } from 'react';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { projectKey } from '@/features/sidebar/projectPaths';
import { type ConversationNode, isTaskRow, type SidebarTree } from '@/features/sidebar/sidebarTree';
import type { SidebarData } from '@/features/sidebar/useSidebarData';
import type { SidebarOpen } from '@/features/sidebar/useSidebarOpen';
import { useHost } from '@/ipc/DaemonProvider';
import type { ConversationIndex } from '@/ipc/types';
import {
  type ClosedConversation,
  noteListed,
  noteToldLinuxOnly,
  useClosedConversations,
  wasListed,
} from './closedConversations';
import { isInListField } from './listFocus';

const NONE: readonly ClosedConversation[] = [];

/**
 * The one to open: not one a tab has, nor one that `isPassedOver`, nor one the person was told
 * opens in the account's Linux alone, for as long as it does.
 */
function lastClosed(
  closed: readonly ClosedConversation[],
  tree: SidebarTree,
  isPassedOver: (session: string) => boolean,
): ClosedConversation | undefined {
  return closed.findLast(({ session, isToldLinuxOnly }) => {
    if (isPassedOver(session)) return false;
    const node = tree.byKey.get(session);
    if (node === undefined || isTaskRow(node)) return true;
    if (isToldLinuxOnly && node.kind === 'conversation' && node.isLinuxOnly) return false;
    return node.tab === null;
  });
}

/** The row of one the list does not have, as before it has read of it. */
function rowOf({ session, cwd, provider }: ClosedConversation): ConversationNode {
  return {
    kind: 'conversation',
    key: session,
    session,
    tab: null,
    indexed: null,
    provider,
    project: projectKey(cwd),
    projectPath: cwd,
    isLinuxOnly: false,
    children: [],
  };
}

/**
 * Whether a conversation was deleted, on the phone or in another window too: the list has had it,
 * and lacks it now. One not read yet, or cut short, says nothing of what it lacks.
 */
function useIsDeleted(slot: number, index: ConversationIndex | null) {
  const sessions = useMemo(
    () => new Set(index?.conversations.map(({ session }) => session)),
    [index],
  );
  useEffect(() => noteListed(slot, sessions), [slot, sessions]);
  const isWhole = index !== null && index.source !== 'unknown' && !index.isPartial;
  return (session: string) => isWhole && !sessions.has(session) && wasListed(slot, session);
}

/** Takes the last closed conversation up again; null while there is none. */
export function useReopenClosed(
  slot: number,
  { tree, index }: Pick<SidebarData, 'tree' | 'index'>,
  opener: Pick<SidebarOpen, 'open'>,
): (() => void) | null {
  const host = useHost();
  const isDeleted = useIsDeleted(slot, index);
  const canReopen = useClosedConversations(
    (state) => lastClosed(state[slot] ?? NONE, tree, isDeleted) !== undefined,
  );
  // Looked up before their tabs open: pressed again meanwhile, it goes on to the one before.
  const opening = useRef(new Set<string>());

  const reopen = () => {
    const closed = useClosedConversations.getState()[slot] ?? NONE;
    const last = lastClosed(
      closed,
      tree,
      (session) => opening.current.has(session) || isDeleted(session),
    );
    if (!last) return;
    const { session } = last;
    // Out of the list's search or a title being changed, the keyboard goes along.
    const active = document.activeElement;
    if (isInListField() && active instanceof HTMLElement) active.blur();
    const row = tree.byKey.get(session);
    const node = row?.kind === 'conversation' ? row : rowOf(last);
    opening.current.add(session);
    // Open elsewhere and left there, it stays the one to open.
    void opener.open(node).finally(() => opening.current.delete(session));
    // That only said where it opens. Its folder may be shared again: passed over, not forgotten.
    if (node.isLinuxOnly) noteToldLinuxOnly(slot, last.cwd);
  };
  useShortcuts([{ shortcut: SHORTCUTS.reopenTab, run: reopen }]);

  useEffect(() => {
    void host.setCanReopen(canReopen).catch(() => {});
  }, [host, canReopen]);
  // Away from the account's page, the menu bar has none to open either.
  useEffect(
    () => () => {
      void host.setCanReopen(false).catch(() => {});
    },
    [host],
  );
  return canReopen ? reopen : null;
}
