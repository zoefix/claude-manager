import { ChevronRight } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import styles from './Evidence.module.css';

/** What a verifier ran and what that printed, under its comment: folded until asked for. */
export function Evidence({ text }: { text: string }) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  return (
    <div className={styles.evidence}>
      <button
        type="button"
        className={styles.toggle}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen(!isOpen)}
      >
        <ChevronRight
          className={styles.chevron}
          data-open={isOpen || undefined}
          aria-hidden="true"
        />
        {t('crew.verify.comment.evidence')}
      </button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          {/* It scrolls, so it is a region the keyboard reaches and scrolls too. */}
          <section
            className={styles.scroller}
            // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region takes focus to scroll by keyboard.
            tabIndex={0}
            aria-label={t('crew.verify.comment.evidence')}
          >
            <pre className={styles.output}>{text}</pre>
          </section>
        </Collapse>
      </div>
    </div>
  );
}
