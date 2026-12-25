// What the app keeps of sub-sessions. Tabs are window state and end with the window, so the link
// from a sub-session to the conversation it was started from is also kept by the CLI's session
// ids, across launches: when both are open again (taken up from history), the list nests them
// again. The rest lasts as long as the tabs.
import { create } from 'zustand';
import { createJSONStorage, persist } from 'zustand/middleware';
import type { TerminalTab } from '@/features/terminal/terminalStore';

/** Links kept across launches, the newest first; older ones are forgotten. */
const MAX_LINKS = 300;
// Before the store: it reads storage while it is created, and checks ids with this.
const SESSION_ID = /^[\w-]{1,128}$/;

export interface SessionLink {
  /** The CLI session id of the conversation it was started from. */
  parent: string;
  title: string;
  at: number;
  /**
   * The id Claude knows the sub-session by, when it is not this session's own: the session it was
   * started under, before a `/clear` in its tab moved it to this one.
   */
  id?: string;
}

interface SubSessionState {
  /** By the sub-session's CLI session id. */
  links: Record<string, SessionLink>;
  /** The title each sub-session was started with, by tab. */
  titles: Record<string, string>;
  /** Sessions a tab is being opened for here, as their start card said they started. */
  adopting: Record<string, true>;
}

export const useSubSessionStore = create<SubSessionState>()(
  persist(() => ({ links: {}, titles: {}, adopting: {} }), {
    name: 'cm:sub-sessions',
    storage: createJSONStorage(() => localStorage),
    partialize: (state) => ({ links: state.links }),
    merge: (persisted, current) => ({ ...current, links: validLinks(persisted) }),
  }),
);

/** Only well-formed links are taken from storage, whatever was written there. */
function validLinks(persisted: unknown): Record<string, SessionLink> {
  const links = (persisted as { links?: unknown } | null)?.links;
  if (typeof links !== 'object' || links === null) return {};
  const kept: Record<string, SessionLink> = {};
  for (const [child, link] of Object.entries(links).slice(0, MAX_LINKS)) {
    const { parent, title, at, id } = (link ?? {}) as Partial<SessionLink>;
    if (!SESSION_ID.test(child) || typeof parent !== 'string' || !SESSION_ID.test(parent)) continue;
    if (typeof title !== 'string' || typeof at !== 'number') continue;
    const isAlias = typeof id === 'string' && SESSION_ID.test(id) && id !== child;
    kept[child] = { parent, title: title.slice(0, 200), at, ...(isAlias ? { id } : {}) };
  }
  return kept;
}

export function nameSubSession(tabId: string, title: string): void {
  useSubSessionStore.setState((state) => ({ titles: { ...state.titles, [tabId]: title } }));
}

/** Whether a tab is a sub-session: one Claude started, or one nested again from history. */
export function isSubSessionTab(tab: Pick<TerminalTab, 'id' | 'parent'>): boolean {
  return tab.parent !== undefined || tab.id in useSubSessionStore.getState().titles;
}

/** The title a sub-session was started with; null for any other tab. */
export function useSubSessionTitle(tabId: string): string | null {
  return useSubSessionStore((state) => state.titles[tabId] ?? null);
}

/**
 * Keeps the link of a sub-session's session to its parent's, the newest first. The id Claude
 * knows it by stays as it was kept; a link without one keeps the session's own.
 */
export function keepLink(child: string, link: SessionLink): void {
  if (!SESSION_ID.test(child) || !SESSION_ID.test(link.parent) || child === link.parent) return;
  useSubSessionStore.setState((state) => {
    const known = state.links[child];
    const given = known?.id ?? link.id;
    const id = given !== undefined && SESSION_ID.test(given) && given !== child ? given : undefined;
    if (known?.parent === link.parent && known.title === link.title && known.id === id) {
      return state;
    }
    const { [child]: _old, ...others } = state.links;
    const kept = Object.entries(others)
      .sort(([, a], [, b]) => b.at - a.at)
      .slice(0, MAX_LINKS - 1);
    const { id: _asked, ...rest } = link;
    return { links: { [child]: { ...rest, ...(id ? { id } : {}) }, ...Object.fromEntries(kept) } };
  });
}

/** Links left for tabs whose conversation has no session yet, by tab. */
const leftLinks = new Map<string, SessionLink>();

/** The tab's conversation gets this link with the first session it goes by. */
export function leaveLink(tabId: string, link: SessionLink): void {
  leftLinks.set(tabId, link);
}

/** What was left for the tab, which now goes by `session`. */
export function takeLeftLink(tabId: string, session: string): void {
  const link = leftLinks.get(tabId);
  if (link) keepLink(session, link);
  leftLinks.delete(tabId);
}

/** A sub-session went by `standIn` until its agent named it `session`: its link goes along. */
export function moveLink(standIn: string, session: string): void {
  const link = useSubSessionStore.getState().links[standIn];
  if (!link) return;
  keepLink(session, link);
  useSubSessionStore.setState((state) => {
    const { [standIn]: _gone, ...links } = state.links;
    return { links };
  });
}

/** Forgets what a closed tab had: its title. Links stay. */
export function forgetSubSessionTab(tabId: string): void {
  leftLinks.delete(tabId);
  useSubSessionStore.setState((state) => {
    if (!(tabId in state.titles)) return state;
    const { [tabId]: _title, ...titles } = state.titles;
    return { titles };
  });
}

/** A tab is being opened here for `session`, or no longer is. */
export function noteAdopting(session: string, isAdopting: boolean): void {
  useSubSessionStore.setState((state) => {
    if ((state.adopting[session] === true) === isAdopting) return state;
    const { [session]: _was, ...others } = state.adopting;
    return { adopting: isAdopting ? { ...others, [session]: true } : others };
  });
}

export function useIsAdopting(session: string | null): boolean {
  return useSubSessionStore((state) => session !== null && state.adopting[session] === true);
}

/** Forgets every link to or from a session that no longer exists. */
export function forgetSessionLinks(session: string): void {
  useSubSessionStore.setState((state) => {
    const kept = Object.entries(state.links).filter(
      ([child, link]) => child !== session && link.parent !== session,
    );
    return kept.length === Object.keys(state.links).length
      ? state
      : { links: Object.fromEntries(kept) };
  });
}
