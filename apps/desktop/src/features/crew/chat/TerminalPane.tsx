import { type CSSProperties, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { PANE_SWITCH_KEYS } from '@/features/claudeChat/paneSwitchKeys';
import { useCloseMenu } from '@/features/claudeChat/useCloseMenu';
import { PhoneTerminalBar } from '@/features/phoneRemote/PhoneTerminalBar';
import { TerminalFitBanner } from '@/features/phoneRemote/TerminalFitBanner';
import { useTerminalCover } from '@/features/terminal/terminalCover';
import { useTerminalConfig } from '@/features/terminal/useTerminalConfig';
import { KeyHint } from '@/ui/KeyHint';
import { Spinner } from '@/ui/Spinner';
import { keepsToastsAbove } from '@/ui/toastFoot';
import { TalkButton } from '../ui/TalkButton';
import { HostTerminal, type TerminalPhase, terminalKeyOf } from './HostTerminal';
import styles from './TerminalPane.module.css';

const TONE: Readonly<Record<TerminalPhase, 'live' | 'wait' | 'off'>> = {
  connecting: 'wait',
  live: 'live',
  gone: 'off',
};

const STATE = {
  connecting: 'crew.terminal.connecting',
  live: 'crew.terminal.live',
  gone: 'crew.terminal.ended',
} as const satisfies Record<TerminalPhase, string>;

/**
 * A conversation's own terminal in its place: where Claude Code's menus and dialogs the chat
 * cannot show are answered. The terminal is a card of its own colors; under it, whether it is
 * live, what typing there does, and a way out of a menu that holds it.
 */
export function TerminalPane({
  chatKey,
  host: hostId,
  instance,
  label,
  name,
  isShown,
  onBack,
}: {
  chatKey: string;
  /** The host its program runs in; none while it does not run. */
  host: string | undefined;
  instance: string | undefined;
  label: string;
  /** Who reads what is typed there. */
  name: string;
  /** Not covered by the conversation. */
  isShown: boolean;
  /** Back to the conversation. */
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const config = useTerminalConfig();
  const [phase, setPhase] = useState<TerminalPhase>('connecting');
  const hasMenu = useChatStore((state) => state.chats[chatKey]?.terminalMenu === true);
  const menu = useCloseMenu(chatKey);
  const host = instance ? hostId : undefined;
  const terminalKey = terminalKeyOf(chatKey);
  const shownPhase: TerminalPhase = host && instance ? phase : 'gone';
  // It stays while the conversation shows: one that found nothing to watch looks again each time
  // the person comes back to it.
  const [attempt, setAttempt] = useState(0);
  const [wasShown, setWasShown] = useState(isShown);
  if (isShown !== wasShown) {
    setWasShown(isShown);
    if (isShown && phase === 'gone') setAttempt(attempt + 1);
  }
  const note = t('crew.terminal.note', { name });
  useTerminalCover(terminalKey, !isShown);

  return (
    <section className={styles.pane} aria-label={label}>
      <div
        className={styles.card}
        data-phase={shownPhase}
        style={
          {
            '--_screen': config.background,
            '--_ink': config.theme.foreground,
          } as CSSProperties
        }
      >
        {shownPhase === 'live' && (
          // Read and reached before the terminal they float over.
          <div className={styles.phones}>
            <TerminalFitBanner host={host} terminal={terminalKey} />
            <PhoneTerminalBar host={host} />
          </div>
        )}
        {host && instance && (
          <div className={styles.screen}>
            <HostTerminal
              key={`${host}-${attempt}`}
              terminalKey={terminalKey}
              host={host}
              instance={instance}
              isShown={isShown}
              onPhase={setPhase}
            />
          </div>
        )}
        <div
          ref={isShown ? keepsToastsAbove : undefined}
          className={styles.typed}
          aria-hidden="true"
        />
        {shownPhase === 'connecting' && (
          <div className={styles.cover} data-phase="connecting">
            <Spinner />
            <span>{t('crew.terminal.connecting')}</span>
          </div>
        )}
        {shownPhase === 'gone' && (
          <div className={styles.cover} data-phase="gone">
            <p className={styles.gone}>{t('crew.terminal.gone')}</p>
            <TalkButton size="small" onPress={onBack}>
              {t('crew.terminal.back')}
              <KeyHint keys={PANE_SWITCH_KEYS} className={styles.key} />
            </TalkButton>
          </div>
        )}
      </div>
      <footer className={styles.foot}>
        <span className={styles.state} data-tone={TONE[shownPhase]} role="status">
          <span className={styles.dot} aria-hidden="true" />
          {t(STATE[shownPhase])}
        </span>
        <span className={styles.note} title={note}>
          {note}
        </span>
        {hasMenu && (
          <TalkButton
            variant="primary"
            size="small"
            isPending={menu.isPending}
            onPress={() => void menu.close()}
          >
            {t('chat.menu.close')}
          </TalkButton>
        )}
      </footer>
    </section>
  );
}
