// What the app keeps of each chat tab beside its conversation: where it was opened, what its
// `claude` starts with, and letting all of it go when the tab closes.

import { useChatStore } from './chatStore';
import { forgetDraft } from './draft/draftStore';
import { forgetHistory } from './history/historyStore';
import { takeHostEnded } from './hosting/hostEnded';
import { isModelName } from './launchMode';
import { isEffort } from './modelCatalog';
import { forgetOrgNotices } from './org/orgNoticeStore';
import { readFolderPrefs } from './prefs/folderPrefs';
import { sessionEffortOf } from './prefs/sessionEffort';
import { forgetPromptHistory } from './promptHistory/promptWalk';
import { firstEffort, keepsModel } from './provider';
import { forgetSubSessions } from './subSession/subSessionActions';
import { tabProvider } from './tabProvider';
import { forgetTasksPanel } from './tasks/tasksPanelStore';
import { forgetDaemonChat } from './viewer/daemonLeave';
import { forgetUnheard } from './viewer/unqueue';
import { forgetCloseAsk } from './worktree/worktreeClose';
import { forgetLaunch, peekLaunchChoice } from './worktree/worktreeLaunch';
import { forgetWorktrees } from './worktree/worktreeSession';

/** The effort a new tab of Claude's starts with, where its model has it: Extra. */
export const DEFAULT_EFFORT = firstEffort('claude');

/** The account and folder each chat tab was opened in; kept until the tab closes. */
const folders = new Map<string, { instance: string; cwd: string }>();

export function noteFolder(tabId: string, instance: string, cwd: string): void {
  folders.set(tabId, { instance, cwd });
}

/** The account and folder a chat tab was opened in; null for a tab that has no chat. */
export function folderOf(tabId: string): { instance: string; cwd: string } | null {
  return folders.get(tabId) ?? null;
}

/**
 * The model a tab's `claude` starts on, for its session alone: the one the tab it came from named,
 * in that spelling. Otherwise none: the CLI starts on its own default, which `/model` keeps (the
 * menu says new conversations go on with a pick), and a resumed conversation on its own model.
 */
export function launchModel(tabId: string): string | null {
  const carried = peekLaunchChoice(tabId)?.model ?? null;
  return carried !== null && isModelName(carried) ? carried : null;
}

/** The model last picked in the folder, for a new conversation whose agent does not keep it. */
export function keptModel(tabId: string, instance: string, cwd: string): string | null {
  const provider = tabProvider(tabId);
  if (keepsModel(provider)) return null;
  const { model } = readFolderPrefs(instance, cwd, provider);
  return model !== null && isModelName(model) ? model : null;
}

/**
 * The effort a tab's `claude` is to start at, for its session alone: the one the conversation ran
 * at in the tab it moved from, else the one the session it takes up last ran at (`--effort` lasts
 * one launch), else the folder's, else the one its agent starts at, null for the model's own. The
 * model it starts on may not have it (`viewer/startEffort.ts`).
 */
export function launchEffort(
  tabId: string,
  instance: string,
  cwd: string,
  session: string | undefined,
): string | null {
  const carried = peekLaunchChoice(tabId)?.effort ?? null;
  if (isEffort(carried)) return carried;
  const ranAt = sessionEffortOf(session);
  if (isEffort(ranAt)) return ranAt;
  const provider = tabProvider(tabId);
  const remembered = readFolderPrefs(instance, cwd, provider).effort;
  return isEffort(remembered) ? remembered : firstEffort(provider);
}

/** The tab closed: everything kept for it goes, the previews of what still waited too. */
export function forgetChat(tabId: string): void {
  forgetCloseAsk(tabId);
  folders.delete(tabId);
  takeHostEnded(tabId);
  forgetHistory(tabId);
  forgetTasksPanel(tabId);
  forgetOrgNotices(tabId);
  forgetWorktrees(tabId);
  forgetLaunch(tabId);
  forgetDraft(tabId);
  forgetPromptHistory(tabId);
  forgetSubSessions(tabId);
  forgetDaemonChat(tabId);
  forgetUnheard(tabId);
  useChatStore.getState().remove(tabId);
}
