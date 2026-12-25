import { create } from 'zustand';
import { forgetPastAgents } from './pastAgents';

export interface TasksPanelState {
  isOpen: boolean;
  /** Takes the whole chat area instead of a column beside the conversation. */
  isWide: boolean;
  isFinishedOpen: boolean;
  /** Rows whose details are showing. */
  expanded: readonly string[];
  /** A row brought to the person's attention; the serial lets the same row be asked for again. */
  focus: { id: string; serial: number } | null;
}

const CLOSED: TasksPanelState = {
  isOpen: false,
  isWide: false,
  isFinishedOpen: true,
  expanded: [],
  focus: null,
};

interface TasksPanelStore {
  tabs: Record<string, TasksPanelState>;
}

export const useTasksPanelStore = create<TasksPanelStore>()(() => ({ tabs: {} }));

export const NO_TASKS_PANEL = CLOSED;

export function updateTasksPanel(
  tabId: string,
  change: (panel: TasksPanelState) => TasksPanelState,
): void {
  useTasksPanelStore.setState((state) => ({
    tabs: { ...state.tabs, [tabId]: change(state.tabs[tabId] ?? CLOSED) },
  }));
}

export function closeTasksPanel(tabId: string): void {
  if (useTasksPanelStore.getState().tabs[tabId]?.isOpen) {
    updateTasksPanel(tabId, (panel) => ({ ...panel, isOpen: false, focus: null }));
  }
}

export function forgetTasksPanel(tabId: string): void {
  forgetPastAgents(tabId);
  useTasksPanelStore.setState((state) => {
    const { [tabId]: _removed, ...tabs } = state.tabs;
    return { tabs };
  });
}
