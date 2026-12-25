import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { saidProvider } from '../provider';
import { tabProvider } from '../tabProvider';

/** Opens another conversation with the same agent beside the tab, in its folder. */
export function openAnother(tabId: string): void {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab) return;
  const origin = document.activeElement;
  const opened = terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...saidProvider(tabProvider(tabId)),
  });
  requestTerminalFocus(opened, origin);
}
