import { Gauge } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CrewBoardBudget } from '@/ipc/types';
import { InfoTip } from '../ui/InfoTip';
import { useWhen } from '../useWhen';
import styles from './BudgetLine.module.css';
import { budgetWords } from './boardWords';

/** Past this share of the hour's turns the meter turns amber. */
const NEARLY = 0.75;

/**
 * What the board cost this hour, always in sight: 「這一小時討論板引起 4 次回合」 with a thin meter
 * of the most it may, and how far the board reaches when that is not every member.
 */
export function BudgetLine({ budget }: { budget: CrewBoardBudget }) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const { line, mode } = budgetWords(budget, clock, t);
  const share = budget.limit > 0 ? Math.min(1, budget.turns / budget.limit) : 0;
  const level = budget.brakedUntil || share >= 1 ? 'over' : share >= NEARLY ? 'near' : 'fine';
  return (
    <div className={styles.line} data-level={level}>
      <Gauge className={styles.icon} aria-hidden="true" />
      <span className={styles.words}>{line}</span>
      <span className={styles.meter} aria-hidden="true">
        <span className={styles.fill} style={{ inlineSize: `${share * 100}%` }} />
      </span>
      {mode && (
        <span className={styles.mode} data-mode={budget.brakedUntil ? 'braked' : budget.mode}>
          {mode}
        </span>
      )}
      <InfoTip label={t('crew.board.budget.label')} className={styles.info}>
        {t('crew.board.budget.about', { limit: budget.limit })}
      </InfoTip>
    </div>
  );
}
