import { ShieldQuestion, TriangleAlert } from 'lucide-react';
import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useCrewTaskStep } from '@/ipc/crewOpsMutations';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewQuestion, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { useFormat, useNow } from '@/lib/useFormat';
import { CopyButton } from '@/ui/CopyButton';
import { showToast } from '@/ui/Toast';
import { AlwaysAllow } from '../approval/AlwaysAllow';
import { CommandSummary, LeadAdvice } from '../approval/ApprovalWords';
import { CommandReveal } from '../approval/CommandReveal';
import { ScriptPanel } from '../approval/ScriptPanel';
import { isForPerson } from '../model/approval';
import { isAccount } from '../model/workers';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import styles from './ApprovalCard.module.css';
import { commandParts } from './commandText';
import { FootCard } from './FootCard';

const TOASTS = {
  approved: 'crewTask.approval.approved',
  always: 'crewTask.approval.approvedAlways',
  alwaysScript: 'crewTask.approval.approvedAlwaysScript',
  denied: 'crewTask.approval.denied',
} as const;

/**
 * A member asks to run a command: what it says the command does and 駕駛員's advice first, the
 * whole of it a press away with what is not seen in it named, then run it or not. With no
 * summary the command itself comes first. A command that runs a project's script shows the
 * script as read when asked; where it was not read, a yes is for this once and says so. One
 * asked of 駕駛員 only says so, until the person decides it instead or it is passed on to them.
 */
export function ApprovalCard({ task, question }: { task: CrewTask; question: CrewQuestion }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const host = useHost();
  const refuse = useRefusal();
  const noteId = useId();
  const labelId = useId();
  const [note, setNote] = useState('');
  const [always, setAlways] = useState(false);
  const [decision, setDecision] = useState<boolean | null>(null);
  const [hasSteppedIn, setHasSteppedIn] = useState(false);
  const deciding = useCrewTaskStep('crew.approve');
  const command = question.command ?? '';
  const parts = useMemo(() => commandParts(command), [command]);
  const hasHidden = parts.some((part) => part.isHidden);
  const name = spacedName(task.memberName);
  const summary = question.summary?.trim();
  const isYours = isForPerson(question);
  const isMine = isYours || hasSteppedIn;

  const { script, isOnceOnly = false } = question;
  const decide = (approve: boolean) => {
    if (deciding.isPending) return;
    setDecision(approve);
    const said = note.trim();
    const stands = approve && always;
    const standing = script ? 'alwaysScript' : 'always';
    // Not by a per-call callback: the card goes once the task moves on, perhaps first.
    void deciding
      .mutateAsync({
        task: task.id,
        question: question.id,
        approve,
        ...(said ? { note: said } : {}),
        ...(stands ? { always: true } : {}),
      })
      .then(
        () =>
          showToast({
            title: tightenPunctuation(
              t(TOASTS[approve ? (stands ? standing : 'approved') : 'denied'], { name }),
            ),
            tone: approve ? 'success' : 'neutral',
          }),
        refuse,
      );
  };

  const whole = (
    <div className={styles.command}>
      <span id={labelId} className="visually-hidden">
        {t('crewTask.approval.command')}
      </span>
      {/* biome-ignore lint/a11y/useSemanticElements: a long command is a scrolled region. */}
      {/* biome-ignore lint/a11y/noNoninteractiveTabindex: the keyboard scrolls it. */}
      <div className={styles.scroll} role="region" aria-labelledby={labelId} tabIndex={0}>
        <pre className={styles.code}>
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
        </pre>
      </div>
      <CopyButton
        className={styles.copy}
        size="small"
        label={t('crewTask.approval.copy')}
        confirmsInTooltip
        onCopy={() => host.copyText(command)}
      />
    </div>
  );

  return (
    <FootCard
      tone={isMine ? 'you' : 'quiet'}
      icon={<ShieldQuestion />}
      title={t(isYours ? 'crewTask.approval.title' : 'crewTask.approval.lead')}
      aside={format.relative(question.at, now)}
    >
      {question.text && <p className={styles.text}>{question.text}</p>}
      {summary && <CommandSummary name={name} text={summary} />}
      {question.passedOn && <LeadAdvice passedOn={question.passedOn} />}
      {summary ? <CommandReveal isOpenAtFirst={hasHidden}>{whole}</CommandReveal> : whole}
      {hasHidden && (
        <p className={styles.warn}>
          <TriangleAlert aria-hidden="true" />
          {t('crewTask.approval.hidden')}
        </p>
      )}
      {script && <ScriptPanel task={task.id} question={question.id} script={script} />}
      <p className={styles.where}>
        {tightenPunctuation(
          t(isAccount(task.worker) ? 'crewTask.approval.runsBy' : 'crewTask.approval.runsHere', {
            name,
          }),
        )}
      </p>
      {isMine ? (
        <>
          {isOnceOnly ? (
            <p className={styles.once}>{t('crewTask.approval.onceOnly')}</p>
          ) : (
            <AlwaysAllow
              isSelected={always}
              isDisabled={deciding.isPending}
              isScript={script !== undefined}
              onChange={setAlways}
            />
          )}
          <div className={styles.decide}>
            <input
              id={noteId}
              className={styles.note}
              type="text"
              value={note}
              placeholder={t('crewTask.approval.note')}
              aria-label={t('crewTask.approval.note')}
              onChange={(event) => setNote(event.target.value)}
              onKeyDown={(event) => {
                // Return must not approve by chance: the buttons decide.
                if (event.key === 'Enter' && !isComposing(event)) event.preventDefault();
              }}
            />
            <TalkButton
              isDisabled={deciding.isPending && decision !== false}
              isPending={deciding.isPending && decision === false}
              onPress={() => decide(false)}
            >
              {t('crewTask.approval.deny')}
            </TalkButton>
            <TalkButton
              variant="primary"
              isDisabled={deciding.isPending && decision !== true}
              isPending={deciding.isPending && decision === true}
              onPress={() => decide(true)}
            >
              {t('crewTask.approval.approve')}
            </TalkButton>
          </div>
        </>
      ) : (
        <TalkButton
          variant="link"
          size="small"
          className={styles.take}
          onPress={() => setHasSteppedIn(true)}
        >
          {t('crewTask.approval.decide')}
        </TalkButton>
      )}
    </FootCard>
  );
}
