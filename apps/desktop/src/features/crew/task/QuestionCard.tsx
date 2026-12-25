import { MessageCircleQuestionMark, SquareTerminal } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewQuestion, TeamMemberRef } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { TalkButton } from '../ui/TalkButton';
import { HeldMenuCard } from './HeldMenuCard';
import styles from './QuestionCard.module.css';
import { programPrompt } from './taskModel';
import type { HeldMenu } from './useHeldMenu';

/**
 * The question a task stopped on, over the box its answer is written in: each suggested answer is
 * one press. One for 駕駛員 only says it waits, until the person steps in. A prompt of the
 * program's own says where to answer it; a menu of its own shows what it shows, and closes.
 */
export function QuestionCard({
  question,
  worker,
  isAnswering,
  isPending,
  onAnswer,
  onStepIn,
  onShowTerminal,
  menu,
}: {
  question: CrewQuestion;
  /** Whose question it is. */
  worker?: TeamMemberRef;
  /** The person answers it: it is theirs, or they stepped in for 駕駛員. */
  isAnswering: boolean;
  isPending: boolean;
  onAnswer: (answer: string) => void;
  onStepIn: () => void;
  /** For one asked in the task's own terminal, while that runs. */
  onShowTerminal?: (() => void) | undefined;
  /** A menu of Claude Code's own holds that terminal. */
  menu?: HeldMenu | undefined;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const headId = useId();
  const options = question.options ?? [];
  const prompt = programPrompt(question, worker);
  const heldMenu = prompt === 'terminal' ? menu : undefined;
  const title = heldMenu
    ? t('crewTask.question.menu')
    : prompt
      ? t(`crewTask.question.${prompt}`)
      : t(`crew.question.${question.to}`);
  return (
    <section className={styles.card} data-to={question.to} aria-labelledby={headId}>
      <header className={styles.head}>
        <MessageCircleQuestionMark className={styles.mark} aria-hidden="true" />
        <h3 id={headId} className={styles.title}>
          {title}
        </h3>
        <span className={styles.when}>{format.relative(question.at, now)}</span>
      </header>
      {heldMenu ? (
        <HeldMenuCard menu={heldMenu} onShowTerminal={onShowTerminal} />
      ) : prompt ? (
        <>
          <p className={styles.text}>
            {t(
              prompt === 'terminal'
                ? 'crewTask.question.answerInTerminal'
                : 'crewTask.question.answerOnCard',
            )}
          </p>
          <p className={styles.said}>{question.text}</p>
        </>
      ) : (
        <p className={styles.text}>{question.text}</p>
      )}
      {prompt === 'terminal' && !heldMenu && onShowTerminal && (
        <TalkButton
          size="small"
          className={styles.step}
          icon={<SquareTerminal size={13} strokeWidth={2} aria-hidden="true" />}
          onPress={onShowTerminal}
        >
          {t('crewTask.question.showTerminal')}
        </TalkButton>
      )}
      {prompt ? null : isAnswering ? (
        options.length > 0 && (
          <fieldset className={styles.options} aria-label={t('crew.question.options')}>
            {options.map((option) => (
              <button
                key={option}
                type="button"
                className={styles.option}
                disabled={isPending}
                onClick={() => onAnswer(option)}
              >
                {option}
              </button>
            ))}
          </fieldset>
        )
      ) : (
        <TalkButton variant="link" size="small" className={styles.step} onPress={onStepIn}>
          {t('crew.question.stepIn')}
        </TalkButton>
      )}
    </section>
  );
}
