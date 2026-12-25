// The chat store's side of tabs on the daemon's engine: how they read as `ChatState`s, and the
// one way their viewer changes.
import { i18n } from '@/i18n';
import type { ChatItem } from '../chatModel';
import { installDaemonProjection, useChatStore } from '../chatStore';
import { optionLabel } from '../permission/PermissionOptions';
import {
  applyViewerInput,
  type ChatViewer,
  type ViewerAction,
  type ViewerInput,
} from './chatViewer';
import { projectDaemonChat } from './daemonProjection';
import { createDaemonChat, type DaemonChatState, settleLocal } from './daemonState';
import type { ProjectionWords } from './toChatState';
import { isClearingOf } from './toDesktopState';

/** One object for the life of the app: rows made with it are kept while it is the same. */
const WORDS: ProjectionWords = {
  optionLabel: (option) => optionLabel(option, i18n.t.bind(i18n)),
  secretAnswer: () => i18n.t('chat.question.answered'),
};

let isInstalled = false;

/** Tells the chat store how a tab on this engine reads; before the first one is put in it. */
export function ensureProjection(): void {
  if (isInstalled) return;
  isInstalled = true;
  installDaemonProjection((viewer) => projectDaemonChat(viewer, WORDS));
}

/** What `viewer` holds, which is no tab's, as the rows a tab would show of it. */
export function shownItems(viewer: ChatViewer): readonly ChatItem[] {
  return projectDaemonChat({ ...createDaemonChat(viewer.chat), viewer }, WORDS).items;
}

export function daemonChatOf(tabId: string): DaemonChatState | null {
  return useChatStore.getState().viewers[tabId] ?? null;
}

export function changeDaemonChat(
  tabId: string,
  change: (state: DaemonChatState) => DaemonChatState,
): void {
  ensureProjection();
  useChatStore.getState().changeViewer(tabId, change);
}

/** Puts the tab's viewer in the chat store, in place of whatever the tab showed. */
export function putDaemonChat(tabId: string, state: DaemonChatState): void {
  ensureProjection();
  useChatStore.getState().putViewer(tabId, state);
}

/** `/clear` ran: what was said until then is no longer this tab's. */
const isCleared = ({ desktop, end }: ChatViewer): boolean =>
  end?.kind === 'cleared' || isClearingOf(desktop);

/**
 * What the tab holds once its viewer went on to `viewer`. `/clear` takes the notices along with
 * the conversation they were about; and one the daemon started again numbers its entries anew, so
 * a place among the former ones means nothing there.
 */
export function withViewer(state: DaemonChatState, viewer: ChatViewer): DaemonChatState {
  const { viewer: was } = state;
  let { notices } = state;
  if (isCleared(viewer) && !isCleared(was)) notices = [];
  else if (was.epoch !== null && was.epoch !== viewer.epoch) {
    notices = notices.filter(({ place }) => place === undefined);
  }
  return settleLocal({ ...state, viewer, notices });
}

/** Gives the tab's viewer one input; returns what it asks for, which the caller carries out. */
export function feedViewer(tabId: string, input: ViewerInput): readonly ViewerAction[] {
  let actions: readonly ViewerAction[] = [];
  changeDaemonChat(tabId, (state) => {
    const step = applyViewerInput(state.viewer, input);
    actions = step.actions;
    return step.viewer === state.viewer ? state : withViewer(state, step.viewer);
  });
  return actions;
}
