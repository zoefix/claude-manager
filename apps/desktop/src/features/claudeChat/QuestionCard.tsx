import type { TFunction } from 'i18next';
import { Fragment, type ReactNode, useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { answerQuestion, answerRequest } from './chatActions';
import type { ChatItem } from './chatModel';
import { ChatButton } from './kit/ChatButton';
import styles from './PermissionCard.module.css';
import { askedWords, isDaemonsOwn } from './permission/cardLines';
import { cardWords } from './permission/ownLines';
import { InPassingNote } from './question/InPassingNote';
import { OwnWords } from './question/OwnWords';
import { SecretWords } from './question/SecretWords';
import { NOTHING, usePicks } from './question/usePicks';
import { useAgentName } from './tabProvider';
import { usePrimaryShortcut } from './usePrimaryShortcut';
import { useCanSkip } from './viewer/useEngineLimits';

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

export interface Question {
  question: string;
  header?: string;
  multiSelect?: boolean;
  /** The answer is for who asks alone: it is not shown here, nor kept. */
  isSecret?: boolean;
  options: { label: string; description?: string }[];
}

export interface Picked {
  labels: readonly string[];
  isOther: boolean;
  other: string;
}

export function questionsOf(input: unknown): Question[] {
  const raw = (input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry): Question[] => {
    if (typeof entry?.question !== 'string' || !Array.isArray(entry?.options)) return [];
    return [
      {
        question: entry.question,
        header: typeof entry.header === 'string' ? entry.header : undefined,
        multiSelect: entry.multiSelect === true,
        isSecret: entry.isSecret === true,
        options: entry.options.flatMap((option: { label?: unknown; description?: unknown }) =>
          typeof option?.label === 'string'
            ? [
                {
                  label: option.label,
                  description:
                    typeof option.description === 'string' ? option.description : undefined,
                },
              ]
            : [],
        ),
      },
    ];
  });
}

/** What was asked first, as it reads, for what a card leaves in the conversation. */
export function firstQuestion(item: RequestItem, t: TFunction): string | undefined {
  const asked = questionsOf(item.input)[0]?.question;
  return asked && askedWords(asked, item.words ?? [], t);
}

/** One question's answer in the form the CLI takes; empty until something is picked. */
export function answerOf(question: Question, picked: Picked): string {
  const other = picked.isOther ? picked.other.trim() : '';
  if (question.multiSelect) return [...picked.labels, ...(other ? [other] : [])].join(', ');
  return picked.isOther ? other : (picked.labels[0] ?? '');
}

export function QuestionCard({
  tabId,
  item,
  isFirst,
  badge,
  keys,
}: {
  tabId: string;
  item: RequestItem;
  /** The first waiting card takes ⌘↩. */
  isFirst: boolean;
  /** Its place among the waiting cards, beside the first question. */
  badge?: ReactNode;
  /** The keys on the submit button. */
  keys?: ReactNode;
}) {
  const { t } = useTranslation();
  const lines = item.words ?? [];
  const agent = useAgentName(tabId);
  const name = isDaemonsOwn(lines) ? 'Claude Manager' : agent;
  const canSkip = useCanSkip(tabId);
  const skipNote = useId();
  const questions = questionsOf(item.input);
  const [picks, update] = usePicks(tabId, item.id, questions);
  const submitButton = useRef<HTMLButtonElement>(null);
  const otherOptions = useRef<(HTMLInputElement | null)[]>([]);

  /** As it reads; an answer goes by the question as it came. */
  const words = (question: Question, index: number) =>
    index === 0 ? askedWords(question.question, lines, t) : question.question;
  const answers = questions.map((question, index) => answerOf(question, picks[index] ?? NOTHING));
  const isComplete = answers.every((answer) => answer.length > 0);
  const submit = () => {
    if (!isComplete) return;
    answerQuestion(
      tabId,
      item.id,
      Object.fromEntries(
        questions.map((question, index) => [question.question, answers[index] ?? '']),
      ),
    );
  };
  // The keys also send what is in the queue: one that nothing waits for leaves them until it is
  // answered.
  const takesKeys = isFirst && (isComplete || !item.isInPassing);
  usePrimaryShortcut(submitButton, takesKeys, isComplete ? submit : null);

  return (
    <section className={styles.card} aria-label={t('chat.question.label', { name })}>
      {item.isInPassing && <InPassingNote name={name} />}
      {questions.map((question, index) => {
        const picked = picks[index] ?? NOTHING;
        const hasOptions = question.options.length > 0;
        const type = question.multiSelect ? 'checkbox' : 'radio';
        const group = `${item.id}-${index}`;
        const asked = words(question, index);
        const ownWords = {
          label: hasOptions
            ? t('chat.question.otherLabel', { question: asked })
            : t('chat.question.answerLabel', { question: asked }),
          value: picked.other,
          isAlone: !hasOptions,
          onChange: (other: string) =>
            update(index, (current) => ({ ...current, isOther: true, other })),
          onSubmit: submit,
          onLeave: hasOptions
            ? () => otherOptions.current[index]?.focus({ preventScroll: true })
            : undefined,
        };
        return (
          <Fragment key={question.question}>
            {index > 0 && <div className={styles.separator} aria-hidden="true" />}
            <fieldset className={styles.block}>
              <legend className={styles.legend}>
                {question.header && <span className={styles.badge}>{question.header}</span>}
                <span className={styles.legendText}>{asked}</span>
                {index === 0 && badge}
              </legend>
              <div className={styles.options}>
                {question.options.map((option) => {
                  const isChecked = picked.labels.includes(option.label);
                  return (
                    <label
                      key={option.label}
                      className={styles.option}
                      data-checked={isChecked || undefined}
                    >
                      <input
                        type={type}
                        name={group}
                        checked={isChecked}
                        onChange={() =>
                          update(index, (current) =>
                            question.multiSelect
                              ? {
                                  ...current,
                                  labels: isChecked
                                    ? current.labels.filter((label) => label !== option.label)
                                    : [...current.labels, option.label],
                                }
                              : { ...current, labels: [option.label], isOther: false },
                          )
                        }
                      />
                      <span className={styles.optionText}>
                        <span className={styles.optionLabel}>
                          {cardWords(option.label, lines, t)}
                        </span>
                        {option.description && (
                          <span className={styles.optionDetail}>
                            {cardWords(option.description, lines, t)}
                          </span>
                        )}
                      </span>
                    </label>
                  );
                })}
                {hasOptions && (
                  <label className={styles.option} data-checked={picked.isOther || undefined}>
                    <input
                      ref={(element) => {
                        otherOptions.current[index] = element;
                      }}
                      type={type}
                      name={group}
                      checked={picked.isOther}
                      onChange={() =>
                        update(index, (current) =>
                          question.multiSelect
                            ? { ...current, isOther: !current.isOther }
                            : { ...current, isOther: true, labels: [] },
                        )
                      }
                    />
                    <span className={styles.optionText}>
                      <span className={styles.optionLabel}>{t('chat.question.other')}</span>
                    </span>
                  </label>
                )}
                {(picked.isOther || !hasOptions) &&
                  (question.isSecret ? (
                    <SecretWords {...ownWords} name={name} />
                  ) : (
                    <OwnWords {...ownWords} />
                  ))}
              </div>
            </fieldset>
          </Fragment>
        );
      })}
      <div className={styles.actions} data-sticky>
        <div className={styles.refuse}>
          <ChatButton
            isDisabled={!canSkip}
            aria-describedby={canSkip ? undefined : skipNote}
            onPress={() => answerRequest(tabId, item.id, 'deny')}
          >
            {t('chat.question.skip')}
          </ChatButton>
          {!canSkip && (
            <span id={skipNote} className={styles.refuseNote}>
              {t('chat.engine.skipUnavailable')}
            </span>
          )}
        </div>
        <div className={styles.accept}>
          <ChatButton
            ref={submitButton}
            variant="primary"
            isDisabled={!isComplete}
            onPress={submit}
          >
            {t('chat.question.submit')}
            {keys}
          </ChatButton>
        </div>
      </div>
    </section>
  );
}
