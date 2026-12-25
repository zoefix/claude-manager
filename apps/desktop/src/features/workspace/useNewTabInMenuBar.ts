import { useEffect } from 'react';
import { defaultProvider } from '@/features/claudeChat/provider';
import { useHost } from '@/ipc/DaemonProvider';
import type { Provider } from '@/ipc/types';

/** With no account on screen the menu bar says what it says for one that has Claude alone. */
const NO_ACCOUNT = defaultProvider({});

/** Has the Mac's menu bar name, beside ⌘T, whom the conversation it opens is with. */
export function useNewTabInMenuBar(usual: Provider): void {
  const host = useHost();
  useEffect(() => {
    void host.setNewTab(usual).catch(() => {});
  }, [host, usual]);
  useEffect(
    () => () => {
      void host.setNewTab(NO_ACCOUNT).catch(() => {});
    },
    [host],
  );
}
