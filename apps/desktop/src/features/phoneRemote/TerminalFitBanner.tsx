import { Smartphone } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { takeSizeBack } from '@/features/terminal/phoneFit';
import { focusTerminal } from '@/features/terminal/terminalRegistry';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { useTerminalFit } from './phonesAtTerminal';
import styles from './TerminalFitBanner.module.css';

/**
 * Over a terminal while a phone has it at the phone's own size, which the terminal shows centred:
 * says so, with a way to take this computer's width back. Typing in the terminal takes it back
 * too. It floats, so it never changes the terminal's size.
 */
export function TerminalFitBanner({
  host,
  terminal,
  className,
}: {
  /** The chat host whose terminal this is; none while it has none. */
  host: string | null | undefined;
  /** The terminal's key: its tab's id, or the watched conversation's. */
  terminal: string;
  className?: string;
}) {
  const { t } = useTranslation();
  const fit = useTerminalFit(host);
  if (!fit) return null;
  return (
    <div className={classNames(styles.banner, className)}>
      <Smartphone className={styles.glyph} aria-hidden="true" />
      <span className={styles.text} role="status">
        {t('chat.phones.fitWidth')}
      </span>
      <Button
        variant="plain"
        size="small"
        className={styles.take}
        onPress={() => {
          takeSizeBack(terminal);
          // The banner goes once the size is back; typing goes on where it lands.
          focusTerminal(terminal);
        }}
      >
        {t('chat.phones.takeWidth')}
      </Button>
    </div>
  );
}
