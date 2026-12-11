import { Keyboard, Smartphone } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { ChatHostPhone } from '@/ipc/types';
import { Banner } from '@/ui/Banner';
import { classNames } from '@/ui/classNames';
import { PhoneTerminalButtons, useHasJustTyped } from './PhoneTerminalActions';
import styles from './PhoneTerminalBar.module.css';
import { usePhonesAtTerminal } from './phonesAtTerminal';

function PhoneLine({ host, phone }: { host: string; phone: ChatHostPhone }) {
  const { t } = useTranslation();
  const hasTyped = useHasJustTyped(phone.typedAt);
  const { name } = phone;
  return (
    <Banner
      tone="info"
      className={styles.line}
      icon={
        <span className={styles.glyph} data-typed={hasTyped || undefined}>
          {hasTyped ? <Keyboard /> : <Smartphone />}
        </span>
      }
      actions={<PhoneTerminalButtons host={host} phone={phone} />}
    >
      <span className={styles.text} data-typed={hasTyped || undefined}>
        {hasTyped ? t('chat.phones.typed', { name }) : t('chat.phones.watching', { name })}
      </span>
    </Banner>
  );
}

/**
 * Over a conversation's terminal while phones have it open: one line each, saying it looks on,
 * or that it just typed, with a way to send it away now and one to stop it coming back. The
 * line floats and takes no room from the terminal, which a new size would redraw. The chat view
 * says the same in its bar instead (`PhoneTerminalChip`).
 */
export function PhoneTerminalBar({
  host,
  className,
}: {
  /** The chat host whose terminal this is; none while it has none. */
  host: string | null | undefined;
  className?: string;
}) {
  const { t } = useTranslation();
  const phones = usePhonesAtTerminal(host);
  if (!host || phones.length === 0) return null;
  return (
    <section className={classNames(styles.bar, className)} aria-label={t('chat.phones.label')}>
      {phones.map((phone) => (
        <PhoneLine key={phone.phone} host={host} phone={phone} />
      ))}
    </section>
  );
}
