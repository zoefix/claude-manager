import { useCallback, useEffect, useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { InstanceView } from '@/ipc/types';
import { startChatTab } from './chatTabStart';
import { paneStyle } from './paneStyle';
import styles from './TerminalView.module.css';
import { subscribeTerminalFocus } from './terminalFocus';
import {
  configureTerminal,
  connectTerminal,
  fitTerminal,
  focusTerminal,
  mountTerminal,
  unmountTerminal,
} from './terminalRegistry';
import { type TerminalTab, useTerminalStore } from './terminalStore';
import { useCopyFromLinux } from './useCopyFromLinux';
import { useTerminalConfig } from './useTerminalConfig';

const FIT_DEBOUNCE_MS = 50;

/** Shows one tab's terminal; its session keeps running while the view is gone. */
export function TerminalView({ tab, view }: { tab: TerminalTab; view: InstanceView }) {
  const { t } = useTranslation();
  const container = useRef<HTMLDivElement>(null);
  const client = useDaemon();
  const host = useHost();
  const copyFromLinux = useCopyFromLinux();
  const openWebLink = useOpenWebLink();
  const reportImageError = useErrorToast();
  const latestImageError = useRef(reportImageError);
  latestImageError.current = reportImageError;
  const imageError = useCallback((error: unknown) => latestImageError.current(error), []);
  const config = useTerminalConfig();
  const latestConfig = useRef(config);
  latestConfig.current = config;
  // Read when the tab connects: the worktree's name the CLI picks, and the session the tab comes
  // to hold, are filled in later, and must not start it over.
  const latestWorktree = useRef(tab.worktree);
  latestWorktree.current = tab.worktree;
  const latestResume = useRef({ resume: tab.resume, fork: tab.fork });
  latestResume.current = { resume: tab.resume, fork: tab.fork };

  useLayoutEffect(() => {
    const element = container.current;
    if (!element) return;
    mountTerminal(tab.id, element, latestConfig.current);
    const stopFocus = subscribeTerminalFocus(
      tab.id,
      element,
      () => focusTerminal(tab.id),
      () => useTerminalStore.getState().active[tab.slot] === tab.id,
    );
    // Only a new tab connects on its own; ended tabs wait for 「重新開啟」, and a tab the
    // background service held is watched again, never started over.
    const current = useTerminalStore.getState().tabs[tab.id];
    if (current?.phase !== 'connecting' || current.held) {
      return () => {
        stopFocus();
        unmountTerminal(tab.id);
      };
    }
    const target = {
      client,
      instance: view.instance.id,
      appVersion: host.appVersion,
      openLink: (url: string) => openWebLink(url, view.instance.id),
      copyText: (text: string) => void host.copyText(text),
      copyFromLinux,
      imageError,
    };
    if (tab.chat) {
      const { resume, fork } = latestResume.current;
      const opened = { id: tab.id, kind: tab.kind, cwd: tab.cwd, mode: tab.mode };
      void startChatTab(opened, target, {
        resume,
        fork,
        worktree: latestWorktree.current,
      });
    } else {
      connectTerminal(tab.id, target, { kind: tab.kind, cwd: tab.cwd });
    }
    return () => {
      stopFocus();
      unmountTerminal(tab.id);
    };
  }, [
    tab.id,
    tab.slot,
    tab.kind,
    tab.cwd,
    tab.chat,
    tab.mode,
    client,
    host,
    copyFromLinux,
    openWebLink,
    imageError,
    view.instance.id,
  ]);

  useEffect(() => {
    configureTerminal(tab.id, config);
    fitTerminal(tab.id);
  }, [tab.id, config]);

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    let timer = 0;
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => fitTerminal(tab.id), FIT_DEBOUNCE_MS);
    });
    observer.observe(element);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
    };
  }, [tab.id]);

  return (
    <section
      ref={container}
      className={styles.terminal}
      style={paneStyle(config)}
      aria-label={t('terminal.region')}
      data-focus-managed
    />
  );
}
