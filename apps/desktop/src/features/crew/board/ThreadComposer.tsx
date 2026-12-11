import { AtSign, Gavel, MessageCircleQuestion, X } from 'lucide-react';
import { type KeyboardEvent, type MouseEvent, type RefObject, useId } from 'react';
import { Button, Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import chat from '@/features/claudeChat/Composer.module.css';
import { ChatIconButton } from '@/features/claudeChat/kit/ChatButton';
import {
  ChatMenuHeader,
  ChatMenuItem,
  ChatPopover,
  menuClass,
} from '@/features/claudeChat/kit/ChatMenu';
import { ICON } from '@/features/claudeChat/kit/icons';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useFieldLayout } from '@/features/claudeChat/useFieldLayout';
import type { CrewTask, CrewThread } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { MAX_CREW_POST_CHARS } from '../lineup/model/limits';
import { setDraft, useReplies } from '../rail/inbox/useReplies';
import { SteerControls } from '../task/SteerControls';
import { openerOf, questionOf } from './boardModel';
import { posterName } from './boardWords';
import styles from './ThreadComposer.module.css';
import type { useBoardActions } from './useBoardActions';

/** Whom a question in the thread goes to: one task, or 駕駛員. */
export type AskTarget = { kind: 'task'; task: string; name: string } | { kind: 'lead' };

/**
 * What the box writes: an answer to the thread's question, a question to one (not chosen yet:
 * null), or the person's decision.
 */
export type ComposeMode =
  | { kind: 'reply' }
  | { kind: 'ask'; to: AskTarget | null }
  | { kind: 'decide' };

/** The draft a thread keeps, the same one its card in the needs-you list writes. */
export function threadDraftKey(thread: string): string {
  return `thread:${thread}`;
}

/**
 * What the box writes unless the person chose otherwise: an answer where the thread holds a
 * question someone else asked (the only answer the daemon takes), else a question to whoever
 * opened it when that is a task or 駕駛員.
 */
export function baseMode(thread: CrewThread, tasks: readonly CrewTask[]): ComposeMode {
  if (questionOf(thread)) return { kind: 'reply' };
  const opener = openerOf(thread)?.by;
  if (opener?.kind === 'lead') return { kind: 'ask', to: { kind: 'lead' } };
  const task = tasks.find((each) => each.id === opener?.task);
  return {
    kind: 'ask',
    to: task ? { kind: 'task', task: task.id, name: task.memberName } : null,
  };
}

/**
 * The box under a thread, the task box's look and keys: Return sends, Shift-Return breaks the
 * line, Escape goes back to what the box writes by itself and then lets go of the keyboard,
 * keeping the words. It answers the thread's question when there is one; 「@」 asks one task or
 * 駕駛員 in the thread; 「我來決定」 makes the words the goal's decision.
 */
export function ThreadComposer({
  thread,
  tasks,
  chosen,
  fieldRef,
  actions,
  onMode,
  onSent,
}: {
  thread: CrewThread;
  /** The goal's tasks that can be asked. */
  tasks: readonly CrewTask[];
  /** What the person chose the box to write; null for what it writes by itself. */
  chosen: ComposeMode | null;
  fieldRef: RefObject<HTMLTextAreaElement | null>;
  actions: ReturnType<typeof useBoardActions>;
  onMode: (mode: ComposeMode | null) => void;
  onSent: () => void;
}) {
  const { t } = useTranslation();
  const hintId = useId();
  const key = threadDraftKey(thread.id);
  const text = useReplies((state) => state.drafts[key] ?? '');
  const isTall = useFieldLayout(fieldRef, text);
  const base = baseMode(thread, tasks);
  const mode = chosen ?? base;
  const words = text.trim();
  const isTooLong = Array.from(words).length > MAX_CREW_POST_CHARS;
  const isSending = actions.running !== null;
  const lacksTarget = mode.kind === 'ask' && mode.to === null;
  const canSend = words !== '' && !isTooLong && !isSending && !lacksTarget;
  const question = questionOf(thread);
  const target =
    mode.kind === 'ask' && mode.to
      ? mode.to.kind === 'lead'
        ? t('crew.lead.name')
        : mode.to.name
      : '';

  const send = async () => {
    if (!canSend) return;
    let said: CrewThread | null;
    if (mode.kind === 'decide') {
      said = await actions.settle(
        { thread: thread.id, to: 'decided', text: words },
        t('crew.board.said.decided'),
      );
    } else if (mode.kind === 'ask') {
      const to = mode.to;
      said = await actions.post(
        {
          goal: thread.goal,
          thread: thread.id,
          kind: 'question',
          ...(to?.kind === 'task' ? { to: [to.task] } : { isToLead: true }),
          text: words,
        },
        t('crew.board.said.posted'),
      );
    } else {
      said = await actions.post(
        { goal: thread.goal, thread: thread.id, kind: 'answer', text: words },
        t('crew.board.said.posted'),
      );
    }
    if (!said) return;
    setDraft(key, '');
    onMode(null);
    onSent();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isComposing(event)) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      if (chosen !== null) onMode(null);
      else fieldRef.current?.blur();
      return;
    }
    if (event.key !== 'Enter' || event.shiftKey) return;
    event.preventDefault();
    void send();
  };

  // The whole box is the text field, except for the controls in it.
  const onFrameMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    const element = event.target as HTMLElement;
    if (element.closest('button, textarea')) return;
    event.preventDefault();
    fieldRef.current?.focus({ preventScroll: true });
  };

  const placeholder = tightenPunctuation(
    mode.kind === 'decide'
      ? t('crew.board.compose.decidePlaceholder')
      : mode.kind === 'ask'
        ? mode.to
          ? t('crew.board.compose.askPlaceholder', { name: spacedName(target) })
          : t('crew.board.compose.askWhoFirst')
        : t('crew.board.compose.replyPlaceholder'),
  );
  const hint = tightenPunctuation(
    isTooLong
      ? t('crew.board.compose.tooLong', { count: MAX_CREW_POST_CHARS })
      : mode.kind === 'decide'
        ? t('crew.board.compose.decideHint')
        : mode.kind === 'ask'
          ? mode.to
            ? t('crew.board.compose.askHint', { name: spacedName(target) })
            : t('crew.board.compose.askWhoHint')
          : question
            ? t('crew.board.compose.replyHint', { name: spacedName(posterName(question.by, t)) })
            : t('crew.board.compose.replyHintBare'),
  );

  return (
    <div className={chat.frame} data-mode={mode.kind}>
      <div className={chat.box}>
        {mode.kind !== 'reply' && (
          <div className={styles.mode} data-mode={mode.kind}>
            {mode.kind === 'decide' ? (
              <Gavel aria-hidden="true" />
            ) : (
              <MessageCircleQuestion aria-hidden="true" />
            )}
            <span className={styles.modeText}>
              {mode.kind === 'decide'
                ? t('crew.board.actions.decide')
                : mode.to
                  ? tightenPunctuation(t('crew.board.compose.asking', { name: spacedName(target) }))
                  : t('crew.board.compose.askWho')}
            </span>
            {chosen !== null && (
              <Button
                className={styles.modeClose}
                aria-label={t(
                  base.kind === 'reply'
                    ? 'crew.board.compose.backToReply'
                    : 'crew.board.compose.backToBase',
                )}
                onPress={() => {
                  onMode(null);
                  fieldRef.current?.focus({ preventScroll: true });
                }}
              >
                <X aria-hidden="true" />
              </Button>
            )}
          </div>
        )}
        {/* biome-ignore lint/a11y/noStaticElementInteractions: a larger target for the field inside. */}
        <div
          className={chat.input}
          data-field-row
          data-tall={isTall || undefined}
          data-held={isSending || undefined}
          onMouseDown={onFrameMouseDown}
        >
          <MenuTrigger>
            <ChatIconButton
              label={t('crew.board.actions.ask')}
              icon={<AtSign {...ICON} />}
              isDisabled={isSending}
            />
            <ChatPopover placement="top start" offset={8} width={280}>
              <Menu
                aria-label={t('crew.board.actions.ask')}
                className={menuClass}
                onAction={(id) => {
                  const picked = String(id);
                  const task = tasks.find((each) => each.id === picked);
                  onMode({
                    kind: 'ask',
                    to: task
                      ? { kind: 'task', task: task.id, name: task.memberName }
                      : { kind: 'lead' },
                  });
                  fieldRef.current?.focus({ preventScroll: true });
                }}
              >
                <ChatMenuHeader>{t('crew.board.compose.askWho')}</ChatMenuHeader>
                <ChatMenuItem id="lead" label={t('crew.lead.name')} />
                {tasks.map((task) => (
                  <ChatMenuItem
                    key={task.id}
                    id={task.id}
                    label={task.memberName}
                    description={task.title}
                  />
                ))}
              </Menu>
            </ChatPopover>
          </MenuTrigger>
          <div className={chat.slot}>
            <textarea
              ref={fieldRef}
              className={chat.field}
              rows={1}
              value={text}
              readOnly={isSending}
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              autoCorrect="off"
              placeholder={placeholder}
              aria-label={placeholder}
              aria-describedby={hintId}
              aria-invalid={isTooLong || undefined}
              onChange={(event) => setDraft(key, event.target.value)}
              onKeyDown={onKeyDown}
            />
          </div>
          <SteerControls
            action={{
              kind: 'send',
              label: mode.kind === 'decide' ? t('crew.board.actions.decide') : t('chat.send'),
              keys: '↩',
              isDisabled: !canSend,
              onPress: () => void send(),
            }}
          />
        </div>
      </div>
      <p id={hintId} className={styles.hint} data-tone={isTooLong ? 'danger' : undefined}>
        {hint}
      </p>
    </div>
  );
}
