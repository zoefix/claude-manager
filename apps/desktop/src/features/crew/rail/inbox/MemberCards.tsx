// What a member waits for the person on: its question, answered in one press or in their own
// words, and a command that waits for their say.
import { FileCodeCorner, TriangleAlert } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import type { CrewScript } from '@/ipc/types';
import { spacedName } from '@/lib/quotes';
import { TextArea } from '@/ui/TextArea';
import { AlwaysAllow } from '../../approval/AlwaysAllow';
import { CommandSummary, LeadAdvice } from '../../approval/ApprovalWords';
import { CommandReveal } from '../../approval/CommandReveal';
import { draftKeyOf } from '../../model/inbox';
import { MemberAvatar } from '../../people/MemberAvatar';
import { WorkerFace } from '../../people/WorkerFace';
import { commandParts } from '../../task/commandText';
import { programPrompt } from '../../task/taskModel';
import { TalkButton } from '../../ui/TalkButton';
import { CardHead, CardText } from './CardParts';
import type { CardProps } from './cardSetting';
import styles from './InboxCard.module.css';
import { OptionButtons } from './OptionButtons';
import { ReplyBox } from './ReplyBox';
import { useAnswers } from './useAnswers';
import { openReply, setDraft, useReplies } from './useReplies';

/** `isPickable`: its task may be picked among others while tasks are, as its row would be. */
function MemberHead({
  item,
  task,
  setting,
  isPickable = false,
}: CardProps & { isPickable?: boolean }) {
  const { project, context, onOpen, selection } = setting;
  const member = context.memberOf(task?.member);
  const worker = task?.worker ?? item.worker?.worker;
  const name = task?.memberName ?? item.worker?.name ?? '';
  const id = item.task;
  const picks = isPickable && id !== undefined && task !== undefined;
  return (
    <CardHead
      face={
        member ? (
          <MemberAvatar project={project.id} member={member} size={18} />
        ) : (
          worker && <WorkerFace worker={worker} name={name} size={18} />
        )
      }
      who={name}
      about={task?.title ?? item.title}
      at={item.at}
      task={id}
      isMarked={picks || !selection.isOn}
      pick={
        picks
          ? {
              isOn: selection.isOn,
              isPicked: selection.ids.has(id),
              press: (isRange) => selection.press(id, isRange),
            }
          : undefined
      }
      onOpen={(at) => {
        if (id) onOpen(id, at);
      }}
    />
  );
}

export function QuestionAsk(props: CardProps) {
  const { item, task, setting } = props;
  const { t } = useTranslation();
  const card = draftKeyOf(item);
  const answers = useAnswers(setting.project.id, card);
  const isWriting = useReplies((state) => state.open[card] === true);
  const write = useRef<HTMLButtonElement>(null);
  const title = task?.title ?? item.title ?? '';
  const prompt = task && programPrompt(task.question, task.worker);
  const { task: id, id: question } = item;
  // Claude Manager's own cards are answered where the program shows them.
  if (prompt) {
    return (
      <>
        <MemberHead {...props} />
        <CardText text={t(`crewRail.question.you.${prompt}`)} />
        <div className={styles.actions}>
          <TalkButton size="small" onPress={() => id && setting.onOpen(id, 'side')}>
            {t('crewRail.tray.openTask')}
          </TalkButton>
        </div>
      </>
    );
  }
  const options = item.options ?? [];
  const send = (answer: string, action = answer) => {
    if (id && question) void answers.answer(id, question, answer, action);
  };
  return (
    <>
      <MemberHead {...props} />
      <CardText text={item.text ?? task?.question?.text ?? ''} />
      <div className={styles.actions}>
        {options.length > 0 && (
          <OptionButtons
            label={t('crewRail.tray.answers')}
            options={options}
            recommended={item.recommended}
            running={answers.running}
            onPick={send}
          />
        )}
        {!isWriting && (
          <Button ref={write} className={styles.quiet} onPress={() => openReply(card)}>
            {t('crewRail.tray.answer')}
          </Button>
        )}
      </div>
      {isWriting && (
        <ReplyBox
          card={card}
          label={t('crewRail.tray.answerTo', { title })}
          placeholder={t('crewRail.tray.answerPlaceholder')}
          isSending={answers.running === 'text'}
          onSend={(text) => send(text, 'text')}
          onClose={() => requestAnimationFrame(() => write.current?.focus())}
        />
      )}
    </>
  );
}

/**
 * A command as the task's approval card shows it: whatever a reader would not see is named, and
 * said so even while it is folded away behind a summary.
 */
function ShownCommand({ command, isFolded = false }: { command: string; isFolded?: boolean }) {
  const { t } = useTranslation();
  const parts = useMemo(() => commandParts(command), [command]);
  const hasHidden = parts.some((part) => part.isHidden);
  const whole = (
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
  );
  return (
    <>
      {isFolded ? <CommandReveal isOpenAtFirst={hasHidden}>{whole}</CommandReveal> : whole}
      {hasHidden && (
        <p className={styles.hiddenWarning}>
          <TriangleAlert aria-hidden="true" />
          {t('crewTask.approval.hidden')}
        </p>
      )}
    </>
  );
}

/**
 * Whether the script the command runs is as this goal approved it, where it is, and the way to
 * its text and changes, which the task shows whole.
 */
function ScriptMark({
  script,
  title,
  onLook,
}: {
  script: CrewScript;
  title: string;
  onLook: () => void;
}) {
  const { t } = useTranslation();
  return (
    <p className={styles.script} data-change={script.change}>
      <FileCodeCorner aria-hidden="true" />
      <span className={styles.scriptWords}>
        <span className={styles.scriptChange}>
          {t('crew.script.marker', { change: t(`crew.script.short.${script.change}`) })}
        </span>
        <code className={styles.scriptPath} title={script.path}>
          <bdi>{script.path}</bdi>
        </code>
      </span>
      <Button
        className={styles.quiet}
        aria-label={t('crew.script.lookFor', { title })}
        onPress={onLook}
      >
        {t('crew.script.look')}
      </Button>
    </p>
  );
}

export function ApprovalAsk(props: CardProps) {
  const { item, task, setting } = props;
  const { t } = useTranslation();
  const card = draftKeyOf(item);
  const answers = useAnswers(setting.project.id, card);
  const note = useReplies((state) => state.drafts[card] ?? '');
  const [isNoting, setIsNoting] = useState(false);
  const [always, setAlways] = useState(false);
  const noteButton = useRef<HTMLButtonElement>(null);
  const asked = task?.question;
  const command = item.detail ?? asked?.command;
  const words = item.text && item.text !== command ? item.text : undefined;
  const summary = (item.summary ?? asked?.summary)?.trim();
  const passedOn = item.passedOn ?? asked?.passedOn;
  const name = spacedName(task?.memberName ?? item.worker?.name ?? '');
  const title = task?.title ?? item.title ?? '';
  const script = item.script ?? asked?.script;
  const isOnceOnly = asked?.isOnceOnly === true;
  const decide = (approve: boolean) => {
    if (item.task && item.id) {
      void answers.decide(item.task, item.id, approve, {
        note: note.trim() || undefined,
        always: approve && always,
        isScript: script !== undefined,
      });
    }
  };
  return (
    <>
      <MemberHead {...props} isPickable />
      <CardText text={words ?? t('crewRail.tray.approvalAsk')} />
      {summary && <CommandSummary name={name} text={summary} isCompact />}
      {passedOn && <LeadAdvice passedOn={passedOn} />}
      {command && <ShownCommand command={command} isFolded={Boolean(summary)} />}
      {script && (
        <ScriptMark
          script={script}
          title={title}
          onLook={() => item.task && setting.onOpen(item.task, 'side')}
        />
      )}
      {isOnceOnly ? (
        <p className={styles.once}>{t('crewTask.approval.onceOnly')}</p>
      ) : (
        <AlwaysAllow
          isSelected={always}
          isDisabled={answers.running !== null}
          isCompact
          isScript={script !== undefined}
          onChange={setAlways}
        />
      )}
      <div className={styles.actions}>
        <TalkButton
          size="small"
          variant="primary"
          aria-label={t('crewRail.tray.approveFor', { title })}
          isPending={answers.running === 'approve'}
          isDisabled={answers.running !== null && answers.running !== 'approve'}
          onPress={() => decide(true)}
        >
          {t('crewRail.tray.approve')}
        </TalkButton>
        <TalkButton
          size="small"
          aria-label={t('crewRail.tray.denyFor', { title })}
          isPending={answers.running === 'deny'}
          isDisabled={answers.running !== null && answers.running !== 'deny'}
          onPress={() => decide(false)}
        >
          {t('crewRail.tray.deny')}
        </TalkButton>
        {!isNoting && note === '' && (
          <Button ref={noteButton} className={styles.quiet} onPress={() => setIsNoting(true)}>
            {t('crewRail.tray.note')}
          </Button>
        )}
      </div>
      {(isNoting || note !== '') && (
        <TextArea
          className={styles.note}
          aria-label={t('crewRail.tray.note')}
          placeholder={t('crewRail.tray.notePlaceholder')}
          rows={2}
          autoFocus={isNoting}
          value={note}
          onChange={(text) => setDraft(card, text)}
          onKeyDown={(event) => {
            // Escape puts the empty box away; with words in it, it stays as it is.
            if (event.key !== 'Escape' || isComposing(event)) return;
            event.preventDefault();
            setIsNoting(false);
            if (note === '') requestAnimationFrame(() => noteButton.current?.focus());
          }}
        />
      )}
    </>
  );
}

/** 駕駛員's hand-in where the project asks first: the command it runs here, then the person's say. */
export function HandInAsk(props: CardProps) {
  const { item, task, setting } = props;
  const { t } = useTranslation();
  const answers = useAnswers(setting.project.id, draftKeyOf(item));
  const command = item.detail;
  const title = task?.title ?? item.title ?? '';
  const id = item.task;
  return (
    <>
      <MemberHead {...props} />
      <CardText text={t('crewRail.tray.handInText')} />
      {command && <ShownCommand command={command} />}
      <div className={styles.actions}>
        <TalkButton
          size="small"
          variant="primary"
          aria-label={t('crewRail.tray.handInFor', { title })}
          isPending={answers.running === 'handIn'}
          onPress={() => id && void answers.handIn(id)}
        >
          {t('crewRail.tray.handIn')}
        </TalkButton>
        <TalkButton size="small" onPress={() => id && setting.onOpen(id, 'side')}>
          {t('crewRail.tray.look')}
        </TalkButton>
      </div>
    </>
  );
}
