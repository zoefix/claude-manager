// Another agent for a conversation nothing was said in yet. An agent keeps its conversations to
// itself, so a tab with the other one opens in this one's place.
import { closeTab } from '@/features/terminal/tabActions';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { InstanceId, Provider } from '@/ipc/types';
import { restoreDraft, takeDraft } from '../draft/draftStore';
import { rememberProvider } from '../prefs/startProvider';
import { closeWalk } from '../promptHistory/promptWalk';
import { saidProvider } from '../provider';
import { tabProvider } from '../tabProvider';
import { isUntouchedTab } from '../unusedTab';

/**
 * Goes on with `provider` in the same folder, with what is in the box, and has the folder's next
 * conversations start with it too. Null once something was said, or when it is with it already.
 */
export function changeAgent(
  tabId: string,
  instance: InstanceId,
  provider: Provider,
): string | null {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab || tabProvider(tabId) === provider || !isUntouchedTab(tabId)) return null;
  const origin = document.activeElement;
  rememberProvider(instance, tab.cwd, provider);
  // Each agent has models, efforts and modes of its own: it starts with those its folder keeps.
  const opened = terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...saidProvider(provider),
  });
  closeWalk(tabId);
  restoreDraft(opened, takeDraft(tabId));
  closeTab(tabId);
  requestTerminalFocus(opened, origin);
  return opened;
}
