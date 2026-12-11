import type { CSSProperties } from 'react';
import type { TerminalConfig } from './terminalRegistry';

/** A terminal's pane in the terminal's colors: its background, and its text's for what edges it. */
export function paneStyle(config: TerminalConfig & { background: string }): CSSProperties {
  return {
    background: config.background,
    ...(config.theme.foreground ? { '--terminal-ink': config.theme.foreground } : {}),
  } as CSSProperties;
}
