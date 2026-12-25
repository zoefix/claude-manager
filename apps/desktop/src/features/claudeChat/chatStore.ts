import { create } from 'zustand';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatPane, ChatState, CliTitle, NoticeCode, PermissionState } from './chatModel';
import { releaseImage } from './kit/imageBlobs';
import type { OrgStatus } from './org/orgStatus';
import type { RewindPoint } from './rewind/rewindActions';
import { hasTabTerminal } from './tabProvider';
import {
  addLocalNotice,
  type DaemonChatState,
  markAnswering,
  seeViewer,
  withView,
} from './viewer/daemonState';
import {
  dismissViewSuggestion,
  setViewCliTitle,
  setViewDraft,
  setViewRewind,
  setViewWorktree,
  showViewAtStart,
  showViewPane,
} from './viewer/viewState';
import type { SessionWorktree } from './worktree/worktreeModel';

interface ChatStore {
  /** Each tab's conversation as the view reads it, made from its viewer. */
  chats: Record<string, ChatState>;
  /** What the daemon told each tab's viewer: every change to one goes through `putViewer`. */
  viewers: Record<string, DaemonChatState>;
  putViewer(tabId: string, viewer: DaemonChatState): void;
  changeViewer(tabId: string, change: (viewer: DaemonChatState) => DaemonChatState): void;
  /** What each account's tabs last learned of its organization, by slot. Not saved. */
  orgBySlot: Record<string, OrgStatus>;
  setHasDraft(tabId: string, hasDraft: boolean): void;
  /** The person typed, sent or pressed Esc: the suggested prompt is no longer offered. */
  dismissSuggestion(tabId: string): void;
  /** `at`: when it happened, for a notice that tells it. */
  notify(tabId: string, code: NoticeCode, detail: string, at?: number): void;
  setRequest(tabId: string, id: string, state: PermissionState, summary?: string): void;
  showPane(tabId: string, pane: ChatPane): void;
  /** Where the session's directory is: a linked worktree, or null. */
  setWorktree(tabId: string, worktree: SessionWorktree | null): void;
  setPendingRewind(tabId: string, point: RewindPoint | null): void;
  /** The tab has been seen since its last turn ended. */
  markSeen(tabId: string): void;
  /** What Claude Code calls the tab's session; one for another session is not kept. */
  setCliTitle(tabId: string, title: CliTitle): void;
  /** The tab is gone. */
  remove(tabId: string): void;
}

let project: ((viewer: DaemonChatState) => ChatState) | null = null;

/** How a tab's viewer reads as a `ChatState`; `daemonStore.ts` installs it. */
export function installDaemonProjection(projection: (viewer: DaemonChatState) => ChatState) {
  project = projection;
}

/** Per-tab chat state. Like the tabs themselves it belongs to this window and is not saved. */
export const useChatStore = create<ChatStore>()((set, get) => {
  const withChat = (state: ChatStore, tabId: string, next: ChatState) => {
    const chat = state.chats[tabId];
    const chats = { ...state.chats, [tabId]: next };
    if (next.org === chat?.org) return { chats };
    // A tab that is already closed has no account to speak for.
    const slot = useTerminalStore.getState().tabs[tabId]?.slot;
    return slot === undefined
      ? { chats }
      : { chats, orgBySlot: { ...state.orgBySlot, [String(slot)]: next.org } };
  };
  const putViewer = (tabId: string, viewer: DaemonChatState) =>
    set((state) => {
      if (!project) return state;
      return {
        ...withChat(state, tabId, project(viewer)),
        viewers: { ...state.viewers, [tabId]: viewer },
      };
    });
  /** Changes the tab's viewer, when it has one. */
  const change = (tabId: string, next: (viewer: DaemonChatState) => DaemonChatState) => {
    const viewer = get().viewers[tabId];
    if (!viewer) return;
    const changed = next(viewer);
    if (changed !== viewer) putViewer(tabId, changed);
  };
  return {
    chats: {},
    viewers: {},
    orgBySlot: {},
    putViewer,
    changeViewer: change,
    setHasDraft(tabId, hasDraft) {
      change(tabId, (tab) => withView(tab, (view) => setViewDraft(view, hasDraft)));
    },
    dismissSuggestion(tabId) {
      const offered = get().chats[tabId]?.suggestion ?? null;
      change(tabId, (tab) => withView(tab, (view) => dismissViewSuggestion(view, offered)));
    },
    notify(tabId, code, detail, at) {
      change(tabId, (tab) => addLocalNotice(tab, code, detail, at));
    },
    setRequest(tabId, id, permission, summary) {
      const answer = { state: permission, summary: summary ?? '' };
      change(tabId, (tab) => markAnswering(tab, id, answer));
    },
    showPane(tabId, pane) {
      if (pane === 'terminal' && !hasTabTerminal(tabId)) return;
      // For what it asks before the conversation begins, the terminal shows until that is answered.
      const show = get().chats[tabId]?.startPrompt ? showViewAtStart : showViewPane;
      change(tabId, (tab) => withView(tab, (view) => show(view, pane)));
    },
    setWorktree(tabId, worktree) {
      change(tabId, (tab) => withView(tab, (view) => setViewWorktree(view, worktree)));
    },
    setPendingRewind(tabId, pendingRewind) {
      change(tabId, (tab) => withView(tab, (view) => setViewRewind(view, pendingRewind)));
    },
    setCliTitle(tabId, title) {
      const session = get().viewers[tabId]?.viewer.chat.session ?? '';
      change(tabId, (tab) => withView(tab, (view) => setViewCliTitle(view, session, title)));
    },
    markSeen(tabId) {
      change(tabId, seeViewer);
    },
    remove(tabId) {
      const viewer = get().viewers[tabId];
      // The daemon keeps the queue; only the previews of what this window sent are its own.
      if (viewer) {
        for (const image of Object.values(viewer.view.sentImages)) releaseImage(image.preview);
      }
      set((state) => {
        const { [tabId]: _removed, ...chats } = state.chats;
        const { [tabId]: _viewer, ...viewers } = state.viewers;
        return { chats, viewers };
      });
    },
  };
});

/** What an account's tabs last learned of its organization; null until one of them has. */
export function useOrgStatusForSlot(slot: string | number): OrgStatus | null {
  return useChatStore((state) => state.orgBySlot[String(slot)] ?? null);
}
