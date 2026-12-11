import { ChevronRight } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import styles from './Approval.module.css';

/**
 * A command in full, one press away; open from the start where it hides characters. A script's
 * text unfolds the same way, under its own words.
 */
export function CommandReveal({
  isOpenAtFirst,
  showLabel,
  hideLabel,
  children,
}: {
  isOpenAtFirst: boolean;
  showLabel?: string;
  hideLabel?: string;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(isOpenAtFirst);
  const label = isOpen
    ? (hideLabel ?? t('crewTask.approval.hideCommand'))
    : (showLabel ?? t('crewTask.approval.showCommand'));
  return (
    <div className={styles.reveal}>
      <Button
        className={styles.revealPress}
        aria-expanded={isOpen}
        aria-controls={panel}
        onPress={() => setIsOpen(!isOpen)}
      >
        <ChevronRight aria-hidden="true" />
        {label}
      </Button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <div className={styles.revealBody}>{children}</div>
        </Collapse>
      </div>
    </div>
  );
}
