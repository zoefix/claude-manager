import { ShieldQuestionMark, TriangleAlert } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewTask } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { waitsForApproval } from '../model/approval';
import { commandParts } from '../task/commandText';
import { TalkButton } from '../ui/TalkButton';
import styles from './ApprovalStrip.module.css';
import { useApproveMany } from './useApproveMany';

/** One command of those to approve, whole, with what a reader would not see named. */
function ApprovalLine({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const { question } = task;
  const parts = useMemo(() => commandParts(question?.command ?? ''), [question?.command]);
  const { script } = question ?? {};
  return (
    <li className={styles.line}>
      <span className={styles.lineHead}>
        <span className={styles.title}>{task.title}</span>
        <span className={styles.who}>{task.memberName}</span>
        {script && (
          <span className={styles.script} data-change={script.change}>
            {t('crew.script.marker', { change: t(`crew.script.short.${script.change}`) })}
          </span>
        )}
      </span>
      <pre className={styles.command}>
        <code>
          {parts.map((part, index) =>
            part.isHidden ? (
              // biome-ignore lint/suspicious/noArrayIndexKey: pieces of one fixed command.
              <mark key={index} className={styles.hidden}>
                {part.text}
              </mark>
            ) : (
              part.text
            ),
          )}
        </code>
      </pre>
    </li>
  );
}

/**
 * Of the picked tasks, those whose command waits for the person's say, decided the same way at
 * once. A yes shows every command whole first, as they were when it was asked for; a no needs
 * no second look.
 */
export function ApprovalStrip({
  project,
  tasks,
  onDone,
}: {
  project: string;
  /** The picked tasks. */
  tasks: readonly CrewTask[];
  onDone: (done: readonly string[]) => void;
}) {
  const { t } = useTranslation();
  const many = useApproveMany(project, onDone);
  const [shown, setShown] = useState<readonly CrewTask[] | null>(null);
  const approvals = tasks.filter(waitsForApproval);
  if (approvals.length === 0) return null;
  const count = approvals.length;
  const hasHidden = (shown ?? []).some((task) =>
    commandParts(task.question?.command ?? '').some((part) => part.isHidden),
  );
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset holds form fields; these are buttons.
    <div
      className={styles.strip}
      role="group"
      aria-label={t('crewRail.approvals.label')}
      data-approvals=""
    >
      <span className={styles.words}>
        <ShieldQuestionMark aria-hidden="true" />
        <span>{t('crewRail.approvals.count', { count })}</span>
      </span>
      <span className={styles.buttons}>
        <TalkButton
          size="small"
          aria-label={t('crewRail.approvals.denyLabel', { count })}
          isPending={many.running === 'deny'}
          isDisabled={many.running === 'approve'}
          onPress={() => many.run('deny', approvals)}
        >
          {t('crewRail.approvals.deny')}
        </TalkButton>
        <TalkButton
          size="small"
          variant="primary"
          data-approve=""
          aria-label={t('crewRail.approvals.approveLabel', { count })}
          isPending={many.running === 'approve'}
          isDisabled={many.running === 'deny'}
          onPress={() => setShown(approvals)}
        >
          {t('crewRail.approvals.approve')}
        </TalkButton>
      </span>
      <AlertDialog
        isOpen={shown !== null}
        onOpenChange={(isOpen) => {
          if (!isOpen) setShown(null);
        }}
        title={t('crewRail.approvals.confirmTitle', { count: shown?.length ?? count })}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="primary"
              onPress={() => {
                close();
                if (shown) many.run('approve', shown);
              }}
            >
              {t('crewRail.approvals.confirmAction', { count: shown?.length ?? count })}
            </Button>
          </>
        )}
      >
        <p>{t('crewRail.approvals.confirmBody')}</p>
        <ul
          className={styles.list}
          aria-label={t('crewRail.approvals.label')}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
          tabIndex={0}
        >
          {(shown ?? []).map((task) => (
            <ApprovalLine key={task.id} task={task} />
          ))}
        </ul>
        {hasHidden && (
          <p className={styles.warn}>
            <TriangleAlert aria-hidden="true" />
            {t('crewTask.approval.hidden')}
          </p>
        )}
      </AlertDialog>
    </div>
  );
}
