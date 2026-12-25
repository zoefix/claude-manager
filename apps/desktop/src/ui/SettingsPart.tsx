import { type ReactNode, type Ref, useId } from 'react';
import styles from './SettingsPart.module.css';

export interface SettingsPartProps {
  title: string;
  /** Right after the title, such as an `InfoTip` on what the part is about. */
  info?: ReactNode;
  /** At the end of the title's line, such as a menu for what the parts are of. */
  action?: ReactNode;
  footer?: ReactNode;
  /** What became of a change made here, such as why it was refused. */
  notice?: ReactNode;
  children: ReactNode;
  ref?: Ref<HTMLDivElement>;
}

/** One part of a `SettingsGroup` that has several: a small heading of its own, then its rows. */
export function SettingsPart({
  title,
  info,
  action,
  footer,
  notice,
  children,
  ref,
}: SettingsPartProps) {
  const titleId = useId();
  return (
    // biome-ignore lint/a11y/useSemanticElements: a part of a card, no landmark of its own
    <div ref={ref} role="group" aria-labelledby={titleId} className={styles.part}>
      <header className={styles.header}>
        <h3 id={titleId} className={styles.title}>
          {title}
        </h3>
        {info}
        {action && <span className={styles.action}>{action}</span>}
      </header>
      <div className={styles.rows}>{children}</div>
      {footer && <p className={styles.footer}>{footer}</p>}
      {notice && <div className={styles.notice}>{notice}</div>}
    </div>
  );
}
