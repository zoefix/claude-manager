// Whose agent a chat tab's conversation is with, for all that shows or starts the tab. It is the
// tab's from the moment it opens; what its host says stands above it, as for a conversation the
// daemon found to be with the other one, and the tab keeps that.
import { create } from 'zustand';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost, Provider } from '@/ipc/types';
import {
  hasTerminal,
  programName,
  providerName,
  providerOf,
  type SaidProvider,
  saidProvider,
} from './provider';

function follow(tabId: string, host: ChatHost): void {
  const { tabs, updateTab } = useTerminalStore.getState();
  const tab = tabs[tabId];
  if (!tab || providerOf(tab.provider) === providerOf(host.provider)) return;
  updateTab(tabId, { provider: host.provider });
}

onHeldHostChange(follow);

/** Those that are no tab's (協作's), by the key the chat knows them by; Claude's go unsaid. */
const useNoTabs = create<{ providers: Readonly<Record<string, Provider>> }>()(() => ({
  providers: {},
}));

/** Notes whose agent the conversation under `key`, which is no tab's, is with. */
export function noteProvider(key: string, said: SaidProvider): void {
  const { provider } = saidProvider(said);
  useNoTabs.setState((state) => {
    if (state.providers[key] === provider) return state;
    const { [key]: _before, ...providers } = state.providers;
    return { providers: provider ? { ...providers, [key]: provider } : providers };
  });
}

export function tabProvider(tabId: string): Provider {
  const host = chatHostOf(tabId);
  if (host) return providerOf(host.provider);
  const tab = useTerminalStore.getState().tabs[tabId];
  return providerOf(tab ? tab.provider : useNoTabs.getState().providers[tabId]);
}

/** With no tab, and nothing noted, what is shown is Claude's. */
export function useTabProvider(tabId: string | undefined): Provider {
  const ofTab = useTerminalStore((state) => (tabId ? state.tabs[tabId]?.provider : undefined));
  const noted = useNoTabs((state) => (tabId ? state.providers[tabId] : undefined));
  return providerOf(ofTab ?? noted);
}

/** The agent's name in the tab's sentences. */
export function useAgentName(tabId: string | undefined): string {
  return providerName(useTabProvider(tabId));
}

/** Its program's, where a sentence is about what runs the conversation. */
export function useProgramName(tabId: string | undefined): string {
  return programName(useTabProvider(tabId));
}

export function hasTabTerminal(tabId: string): boolean {
  return hasTerminal(tabProvider(tabId));
}

export function useHasTabTerminal(tabId: string): boolean {
  return hasTerminal(useTabProvider(tabId));
}
