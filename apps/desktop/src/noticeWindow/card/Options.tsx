import { Check } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { DeskNoticeQuestion } from '@/ipc/types';
import { plainLine, plainParagraphs } from '@/lib/plainText';
import { MOST_TEXT } from '../words/say';
import styles from './Options.module.css';
import { isShort } from './short';

/** The daemon has a longer one answered in the app. */
const MOST_LABEL = 200;

export interface OptionsProps {
  question: DeskNoticeQuestion;
  /** What stands on an option as the person reads it; it is picked by the label it came with. */
  read: (text: string) => string;
  picked: readonly string[];
  /** The answer is on its way: what was not picked steps back. */
  isDecided: boolean;
  isDisabled: boolean;
  onPick: (label: string) => void;
}

/** The answers offered, a row each. Picking one of a single choice answers; checks add up. */
export function Options({ question, read, picked, isDecided, isDisabled, onPick }: OptionsProps) {
  const { t } = useTranslation();
  const { options, isMulti } = question;
  return (
    <ul
      className={styles.options}
      aria-label={t('notices.options')}
      data-decided={(isDecided && picked.length > 0) || undefined}
    >
      {options.map((option, index) => {
        const isPicked = picked.includes(option.label);
        const detail = plainParagraphs(read(option.description ?? ''), MOST_TEXT);
        return (
          <li key={option.label} className={styles.item}>
            <button
              type="button"
              className={styles.option}
              data-picked={isPicked || undefined}
              data-stop=""
              data-option={index + 1}
              {...(isMulti
                ? { role: 'checkbox', 'aria-checked': isPicked }
                : { 'aria-pressed': isPicked })}
              aria-keyshortcuts={index < 9 ? String(index + 1) : undefined}
              disabled={isDisabled}
              onClick={() => onPick(option.label)}
            >
              <span className={isMulti ? styles.check : styles.key} aria-hidden="true">
                {isMulti || isPicked ? <Check size={12} strokeWidth={3.2} /> : index + 1}
              </span>
              <span className={styles.words}>
                <span className={styles.label}>{plainLine(read(option.label), MOST_LABEL)}</span>
                {detail !== '' && (
                  <span className={styles.detail} data-short={isShort(detail) || undefined}>
                    {detail}
                  </span>
                )}
              </span>
              {option.isRecommended && (
                <span className={styles.recommended}>{t('notices.recommended')}</span>
              )}
            </button>
          </li>
        );
      })}
    </ul>
  );
}
