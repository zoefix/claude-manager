// Which of 「任務｜討論」 the right column shows, per project: kept across launches, and set from
// anywhere on the page (a teammate's card in a task's conversation shows the board).
import { create } from 'zustand';
import { placeOf, rememberPlace } from '../placeMemory';
import type { PanelTab } from './PanelTabs';

const useTabs = create<{ tabs: Readonly<Record<string, PanelTab>> }>()(() => ({ tabs: {} }));

function kept(project: string): PanelTab {
  return placeOf(project)?.panel === 'board' ? 'board' : 'tasks';
}

export function usePanelTab(project: string): PanelTab {
  return useTabs((state) => state.tabs[project]) ?? kept(project);
}

export function setPanelTab(project: string, tab: PanelTab): void {
  useTabs.setState(({ tabs }) => ({ tabs: { ...tabs, [project]: tab } }));
  rememberPlace(project, { panel: tab === 'board' ? 'board' : undefined });
}
