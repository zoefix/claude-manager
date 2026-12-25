// What only this window's tab knows of a conversation the daemon runs: its phase and pane, the
// box, and what this app itself asked or was told (`protocol.md`, (b) 只屬於畫面). The rules are
// `chatModel.ts`'s and `chatStore.ts`'s for the same fields, which the app's own engine keeps.
import type { ChatEndReason } from '@/gen/proto';
import type { ChatPane, ChatPhase, CliTitle, UnavailableReason } from '../chatModel';
import type { RewindPoint } from '../rewind/rewindActions';
import type { SessionWorktree } from '../worktree/worktreeModel';

/** An image this window sent, by the id `chat.addImage` gave it: what its thumbnail shows. */
export interface SentImage {
  /** Object URL for the thumbnail. */
  preview: string;
  file: Blob;
  ext: string;
}

export interface ChatViewState {
  phase: ChatPhase;
  reason: UnavailableReason | null;
  pane: ChatPane;
  /**
   * The terminal shows for what it asks before the conversation begins (`startPrompt`), and only
   * as long as it asks: after that the tab is back in its `pane`.
   */
  isAtStart: boolean;
  /** The CLI's version, when this app learned it: the contract does not carry it. */
  cli: string | null;
  hasDraft: boolean;
  isLoadingHistory: boolean;
  pendingRewind: RewindPoint | null;
  /** The title Claude Code keeps for the session, as `chat.ask read_title` said. */
  cliTitle: CliTitle | null;
  /** The linked worktree the session's directory is in, as `chat.ask worktree_status` said. */
  worktree: SessionWorktree | null;
  sentImages: Readonly<Record<string, SentImage>>;
  /** Tasks the person cleared from the panel, by id. */
  clearedTasks: readonly string[];
  /** The suggested prompt the person dismissed, hidden while the daemon still offers it. */
  dismissedSuggestion: string | null;
}

export const INITIAL_VIEW: ChatViewState = {
  phase: 'starting',
  reason: null,
  pane: 'terminal',
  isAtStart: false,
  cli: null,
  hasDraft: false,
  isLoadingHistory: false,
  pendingRewind: null,
  cliTitle: null,
  worktree: null,
  sentImages: {},
  clearedTasks: [],
  dismissedSuggestion: null,
};

/** The conversation is open: the chat shows, as `activate` shows it. */
export function activateView(view: ChatViewState, cli: string | null = view.cli): ChatViewState {
  return view.phase === 'active' ? view : { ...view, phase: 'active', cli, pane: 'chat' };
}

/** Nothing to choose before the conversation is open; once it ended, what was said still shows. */
export function showViewPane(view: ChatViewState, pane: ChatPane): ChatViewState {
  const isOpen = view.phase === 'active' || view.phase === 'unavailable';
  return !isOpen || view.pane === pane ? view : { ...view, pane };
}

/** As `showViewPane`, while the terminal asks something before the conversation begins. */
export function showViewAtStart(view: ChatViewState, pane: ChatPane): ChatViewState {
  const isAtStart = pane === 'terminal';
  const shown = isAtStart ? view : showViewPane(view, pane);
  return shown.isAtStart === isAtStart ? shown : { ...shown, isAtStart };
}

/** The terminal is done asking. */
export function leaveViewStart(view: ChatViewState): ChatViewState {
  return view.isAtStart ? { ...view, isAtStart: false } : view;
}

export function setViewDraft(view: ChatViewState, hasDraft: boolean): ChatViewState {
  return view.hasDraft === hasDraft ? view : { ...view, hasDraft };
}

export function setViewRewind(view: ChatViewState, point: RewindPoint | null): ChatViewState {
  return view.pendingRewind === point ? view : { ...view, pendingRewind: point };
}

export function setViewWorktree(
  view: ChatViewState,
  worktree: SessionWorktree | null,
): ChatViewState {
  return view.worktree === worktree ? view : { ...view, worktree };
}

/** What Claude Code calls the session; one for another session is not kept. */
export function setViewCliTitle(
  view: ChatViewState,
  session: string,
  title: CliTitle,
): ChatViewState {
  if (title.session !== session) return view;
  const was = view.cliTitle;
  if (
    was?.session === title.session &&
    was.title === title.title &&
    was.isCustom === title.isCustom
  )
    return view;
  return { ...view, cliTitle: title };
}

export function noteSentImage(view: ChatViewState, id: string, image: SentImage): ChatViewState {
  return { ...view, sentImages: { ...view.sentImages, [id]: image } };
}

/** Images no longer shown anywhere: their previews may be released. */
export function forgetSentImages(view: ChatViewState, ids: readonly string[]): ChatViewState {
  if (!ids.some((id) => id in view.sentImages)) return view;
  const sentImages = { ...view.sentImages };
  for (const id of ids) delete sentImages[id];
  return { ...view, sentImages };
}

export function clearViewTasks(view: ChatViewState, ids: readonly string[]): ChatViewState {
  const added = [...new Set(ids)].filter((id) => !view.clearedTasks.includes(id));
  return added.length === 0 ? view : { ...view, clearedTasks: [...view.clearedTasks, ...added] };
}

export function revealViewTasks(view: ChatViewState, ids: readonly string[]): ChatViewState {
  const kept = view.clearedTasks.filter((id) => !ids.includes(id));
  return kept.length === view.clearedTasks.length ? view : { ...view, clearedTasks: kept };
}

/** The person typed, sent or pressed Esc: the suggestion offered now is no longer shown. */
export function dismissViewSuggestion(
  view: ChatViewState,
  suggestion: string | null,
): ChatViewState {
  return suggestion === null || view.dismissedSuggestion === suggestion
    ? view
    : { ...view, dismissedSuggestion: suggestion };
}

/** Terminal only from now on, as `fallBack` leaves a tab. */
export function fallBackView(view: ChatViewState, reason: UnavailableReason): ChatViewState {
  return { ...endView(view, reason), pane: 'terminal' };
}

/** The conversation ended: what was said in it stays to be read, in the pane it was in. */
export function endView(view: ChatViewState, reason: UnavailableReason): ChatViewState {
  return { ...view, phase: 'unavailable', reason, isAtStart: false, pendingRewind: null };
}

/** Why a conversation's end leaves only the terminal, in the words the tab already has. */
export function unavailableReason(reason: ChatEndReason): UnavailableReason {
  switch (reason) {
    case 'failed':
      return 'bridge_failed';
    case 'unsupported':
      return 'cli_unsupported';
    default:
      return 'bridge_ended';
  }
}
