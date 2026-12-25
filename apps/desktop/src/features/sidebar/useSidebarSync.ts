// What the sidebar keeps in step with what it shows: which conversations the person has seen,
// the daemon's copy of the sub-session links the app knows of, and the order the keys that step
// through tabs follow.
import { useEffect, useRef } from 'react';
import { useSubSessionStore } from '@/features/claudeChat/subSession/subSessionStore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ConversationIndex, InstanceId } from '@/ipc/types';
import { markSeen, meetAccount } from './sidebarStore';
import { type SidebarTree, tabsInOrder } from './sidebarTree';

function hasFocus(): boolean {
  return document.visibilityState === 'visible' && document.hasFocus();
}

/**
 * The conversation on screen counts as seen while the window has the focus, and as it was when
 * the person moved on from it.
 */
export function useSeenTracking(
  account: InstanceId,
  index: ConversationIndex | null,
  tree: SidebarTree,
  current: string | null,
): void {
  const session = (() => {
    const node = current ? tree.byKey.get(current) : undefined;
    if (node?.kind === 'shell') return node.tab.continues?.session ?? null;
    return node?.kind === 'conversation' ? node.session : null;
  })();
  const updatedAt = (() => {
    const node = session ? tree.byKey.get(session) : undefined;
    return node?.kind === 'conversation' && node.indexed ? Date.parse(node.indexed.updatedAt) : 0;
  })();

  useEffect(() => {
    if (index) meetAccount(account, Date.now());
  }, [account, index]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: an account just met is marked too
  useEffect(() => {
    if (!session) return;
    const look = () => {
      if (hasFocus()) markSeen(session, Math.max(Date.now(), updatedAt));
    };
    look();
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
      // Leaving it: what it held until now was in front of the person.
      if (hasFocus()) markSeen(session, Date.now());
    };
  }, [account, session, updatedAt]);
}

const told = new Set<string>();

/**
 * Hands the daemon the sub-session links the app keeps in this window for the account's
 * conversations, so they nest in every window and after the app's own storage is gone. Each link
 * is told once per launch.
 */
export function useLinkSync(account: InstanceId, tree: SidebarTree): void {
  const client = useDaemon();
  const links = useSubSessionStore((state) => state.links);
  useEffect(() => {
    for (const [child, link] of Object.entries(links)) {
      const node = tree.byKey.get(child);
      if (node?.kind !== 'conversation') continue;
      if (node.indexed?.parent === link.parent && (node.indexed.givenTitle ?? '') === link.title) {
        continue;
      }
      const key = `${account}\u0000${child}\u0000${link.parent}\u0000${link.title}`;
      if (told.has(key)) continue;
      told.add(key);
      void client
        .call('conversations.link', {
          instance: account,
          session: child,
          parent: link.parent,
          title: link.title || null,
        })
        .catch(() => told.delete(key));
    }
  }, [client, account, links, tree]);
}

const NO_TABS: readonly string[] = [];

/**
 * The keys that step through tabs (⌘1–9, ⇧⌘[ ⇧⌘]) follow the sidebar's order. An order already
 * written since the tabs last stood in the sidebar's order is not written again: a list that looks
 * at the order it writes would go round those orders for good, two of them or more.
 */
export function useTabOrderSync(slot: number, tree: SidebarTree): void {
  const arrange = useTerminalStore((state) => state.arrange);
  const stored = useTerminalStore((state) => (state.order[slot] ?? NO_TABS).join('\n'));
  const order = tabsInOrder(tree).join('\n');
  const last = useRef('');
  // What was written since the tabs last stood in the sidebar's order.
  const written = useRef<string[]>([]);
  useEffect(() => {
    if (order === stored) written.current = [];
    if (order === last.current) return;
    last.current = order;
    if (!order || written.current.includes(order)) return;
    written.current = [...written.current, order];
    arrange(slot, order.split('\n'));
  }, [arrange, slot, order, stored]);
}
