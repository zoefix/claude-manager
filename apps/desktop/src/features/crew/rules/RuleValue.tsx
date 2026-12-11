import { TriangleAlert } from 'lucide-react';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewRule } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { classNames } from '@/ui/classNames';
import { commandParts } from '../task/commandText';
import styles from './Rules.module.css';
import { SHELL_SYNTAX } from './ruleModel';

/**
 * A rule as the person confirms it: its kind in words, then its value as it will be matched, with
 * whatever a reader would not see in it named.
 */
export function RuleValue({
  rule,
  isCompact = false,
}: {
  rule: Pick<CrewRule, 'kind' | 'value'>;
  isCompact?: boolean;
}) {
  const { t } = useTranslation();
  const parts = useMemo(() => commandParts(rule.value), [rule.value]);
  const hasHidden = parts.some((part) => part.isHidden);
  return (
    <>
      <p className={classNames(styles.value, isCompact && styles.compact)}>
        <span className={styles.kind}>{t(`crew.rules.kinds.${rule.kind}`)}</span>
        <code className={styles.code}>
          {parts.map((part, index) =>
            part.isHidden ? (
              // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed value.
              <mark key={index} className={styles.hidden}>
                {part.text}
              </mark>
            ) : (
              part.text
            ),
          )}
        </code>
      </p>
      {hasHidden && (
        <p className={styles.warn}>
          <TriangleAlert aria-hidden="true" />
          {t('crew.rules.hidden')}
        </p>
      )}
    </>
  );
}

/**
 * What a rule of this kind lets through, in a sentence; `withNote`, for one proposed, what
 * confirming it does too.
 */
export function RuleCovers({
  rule,
  withNote = false,
}: {
  rule: Pick<CrewRule, 'kind'>;
  withNote?: boolean;
}) {
  const { t } = useTranslation();
  const covers = t(`crew.rules.explain.${rule.kind}`, { symbols: SHELL_SYNTAX });
  return (
    <p className={styles.covers}>
      {withNote ? tightenPunctuation(`${covers} ${t('crew.rules.note')}`) : covers}
    </p>
  );
}
