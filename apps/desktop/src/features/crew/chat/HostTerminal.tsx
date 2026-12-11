import { useEffect, useLayoutEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { paneStyle } from '@/features/terminal/paneStyle';
import terminalStyles from '@/features/terminal/TerminalView.module.css';
import { entries } from '@/features/terminal/terminalEntries';
import {
  configureTerminal,
  disposeTerminal,
  fitTerminal,
  focusTerminal,
  mountTerminal,
  reattachTerminal,
  type SessionTarget,
  terminalSizeOf,
} from '@/features/terminal/terminalRegistry';
import { useCopyFromLinux } from '@/features/terminal/useCopyFromLinux';
import { useTerminalConfig } from '@/features/terminal/useTerminalConfig';
import type { HeldTerminalSession } from '@/ipc/client';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';

/** A size that keeps changing (a column dragged) refits at most this often, and once it settles. */
const FIT_EVERY_MS = 120;
const FIT_SETTLE_MS = 50;

export type TerminalPhase = 'connecting' | 'live' | 'gone';

/** The terminal a watched conversation runs in, under a key no tab or chat uses. */
export function terminalKeyOf(chatKey: string): string {
  return `${chatKey}-terminal`;
}

/**
 * The window lets go of the terminal and the program goes on: the daemon runs it, and only the
 * daemon ends it. A held session's `close` would end it.
 */
function letGo(key: string): void {
  const entry = entries.get(key);
  const session = entry?.session as HeldTerminalSession | null | undefined;
  if (entry && session) {
    session.detach();
    entry.session = null;
  }
  disposeTerminal(key);
}

/** Whether the keyboard is the terminal's to take: nowhere, or in the terminal already. */
function isFocusFree(element: HTMLElement): boolean {
  const active = document.activeElement;
  return active === null || active === document.body || element.contains(active);
}

/**
 * A conversation's own terminal, watched live (`chatHost.attach`): what the daemon kept is
 * replayed, then every key typed here goes to its Claude Code. Its size follows this view while it
 * shows. Live, it takes the keyboard only while it shows and nothing else holds it.
 */
export function HostTerminal({
  terminalKey: key,
  host,
  instance,
  isShown,
  onPhase,
}: {
  terminalKey: string;
  host: string;
  instance: string;
  /** Not covered by the conversation. */
  isShown: boolean;
  onPhase: (phase: TerminalPhase) => void;
}) {
  const { t } = useTranslation();
  const container = useRef<HTMLElement>(null);
  const client = useDaemon();
  const appHost = useHost();
  const copyFromLinux = useCopyFromLinux();
  const openWebLink = useOpenWebLink();
  const config = useTerminalConfig();
  const latestConfig = useRef(config);
  latestConfig.current = config;
  const latestPhase = useRef(onPhase);
  latestPhase.current = onPhase;
  const latestShown = useRef(isShown);
  latestShown.current = isShown;

  useLayoutEffect(() => {
    const element = container.current;
    if (!element) return;
    mountTerminal(key, element, latestConfig.current);
    let isGone = false;
    latestPhase.current('connecting');
    const target: SessionTarget = {
      client,
      instance,
      appVersion: appHost.appVersion,
      openLink: (url) => openWebLink(url, instance),
      copyText: (text) => void appHost.copyText(text),
      copyFromLinux,
    };
    void reattachTerminal(key, target, host).then(() => {
      if (isGone) return;
      const isLive = (entries.get(key)?.session ?? null) !== null;
      latestPhase.current(isLive ? 'live' : 'gone');
      if (isLive && latestShown.current && isFocusFree(element) && terminalSizeOf(key)) {
        focusTerminal(key);
      }
    });
    return () => {
      isGone = true;
      letGo(key);
    };
  }, [key, host, instance, client, appHost, copyFromLinux, openWebLink]);

  useEffect(() => {
    configureTerminal(key, config);
    fitTerminal(key);
  }, [key, config]);

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    let timer = 0;
    let lastFit = 0;
    const refit = () => {
      lastFit = Date.now();
      fitTerminal(key);
    };
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      // Each resize of the program redraws its screen: while the size is still moving it is
      // asked now and then, and once more when it stops.
      if (Date.now() - lastFit >= FIT_EVERY_MS) refit();
      timer = window.setTimeout(refit, FIT_SETTLE_MS);
    });
    observer.observe(element);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
    };
  }, [key]);

  return (
    // Esc in the terminal is Claude Code's, never the page's.
    <section
      ref={container}
      className={terminalStyles.terminal}
      style={paneStyle(config)}
      aria-label={t('terminal.region')}
      onKeyDown={(event) => {
        if (event.key === 'Escape') event.stopPropagation();
      }}
      data-focus-managed
    />
  );
}
