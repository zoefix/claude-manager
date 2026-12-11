import { Check, CircleDashed } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { useChatStore } from './chatStore';
import { ICON_SM } from './kit/icons';
import { stillWhenUnseen } from './kit/stillWhenUnseen';
import styles from './PlanCard.module.css';
import type { PlanItem } from './protocol';
import { useTurnPlan } from './useTurnPlan';

const NO_PLAN: readonly PlanItem[] = [];
/** The gap between the transcript column's children (ChatTranscript.module.css). */
const COLUMN_GAP = '12px';

function StatusMark({ status }: { status: PlanItem['status'] }) {
  const { t } = useTranslation();
  const label = t(`chat.plan.${status}`);
  if (status === 'completed') {
    return (
      <span className={styles.done} role="img" aria-label={label}>
        <Check size={10} strokeWidth={2.5} aria-hidden="true" />
      </span>
    );
  }
  if (status === 'in_progress') {
    return <span ref={stillWhenUnseen} className={styles.progress} role="img" aria-label={label} />;
  }
  return (
    <span className={styles.pending} role="img" aria-label={label}>
      <CircleDashed {...ICON_SM} />
    </span>
  );
}

/**
 * The task list Claude keeps while it works, under the latest message: the one the running turn
 * wrote, until that turn ends.
 */
export function PlanCard({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const isRunning = useChatStore((state) => state.chats[tabId]?.isRunning === true);
  const turnStartedAt = useChatStore((state) => state.chats[tabId]?.turnStartedAt ?? null);
  const written = useChatStore((state) => state.chats[tabId]?.plan ?? NO_PLAN);
  const plan = useTurnPlan(written, turnStartedAt);
  return (
    <PlanFold isShown={isPlanShown(plan, isRunning)}>
      <section className={styles.plan} aria-label={t('chat.plan.title')}>
        <div className={styles.head}>{t('chat.plan.title')}</div>
        <PlanItems plan={plan} />
      </section>
    </PlanFold>
  );
}

/** Whether a task list is shown: only while its turn runs, however many steps are left. */
export function isPlanShown(plan: readonly PlanItem[], isRunning: boolean): boolean {
  return isRunning && plan.length > 0;
}

/**
 * A task list's place under the transcript: once its turn ends it folds away as it last was, the
 * step under way stopping where it is.
 */
export function PlanFold({ isShown, children }: { isShown: boolean; children: ReactNode }) {
  return (
    <Collapse isOpen={isShown} gap={COLUMN_GAP} className={styles.fold}>
      {children}
    </Collapse>
  );
}

/** The steps of a task list, each with its mark. */
export function PlanItems({ plan, id }: { plan: readonly PlanItem[]; id?: string }) {
  return (
    <ul id={id} className={styles.list}>
      {plan.map((item, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the whole list is replaced on each update.
        <li key={index} className={styles.item} data-status={item.status}>
          <StatusMark status={item.status} />
          <span>{item.content}</span>
        </li>
      ))}
    </ul>
  );
}
