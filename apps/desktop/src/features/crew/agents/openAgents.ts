// Which tasks show their subagents' list, for as long as the app runs: the rail and a task's
// details open and close the same one.
import { create } from 'zustand';

const useOpen = create<{ open: ReadonlySet<string> }>()(() => ({ open: new Set() }));

export function useAgentsOpen(task: string): boolean {
  return useOpen((state) => state.open.has(task));
}

export function setAgentsOpen(task: string, isOpen: boolean): void {
  useOpen.setState(({ open }) => {
    const next = new Set(open);
    if (isOpen) next.add(task);
    else next.delete(task);
    return { open: next };
  });
}

/** For tests: every list closed. */
export function resetAgentsOpen(): void {
  useOpen.setState({ open: new Set() });
}
