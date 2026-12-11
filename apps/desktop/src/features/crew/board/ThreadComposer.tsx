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
import { openerOf } from './boardModel';
import { posterName } from './boardWords';
import styles from './ThreadComposer.module.css';
import type { useBoardActions } from './useBoardActions';

/** Whom a question in the thread goes to: one task, or 駕駛員. */
export type AskTarget = { kind: 'task'; task: string; name: string } | { kind: 'lead' };

/** What the box writes: a reply, a question to one, or the person's decision. */
export type ComposeMode = { kind: 'reply' } | { kind: 'ask'; to: AskTarget } | { kind: 'decide' };

export const REPLY: ComposeMode = { kind: 'reply' };

/** The draft a thread keeps, the same one its card in the needs-you list writes. */
export function threadDraftKey(thread: string): string {
  return `thread:${thread}`;
}

/**
 * The box under a thread, the task box's look and keys: Return sends, Shift-Return breaks the
 * line, Escape goes back to a plain reply and then lets go of the keyboard, keeping the words. 「@」
 * asks one task or 駕駛員 in the thread; 「我來決定」 makes the words the goal's decision.
 */
export function ThreadComposer({
  thread,
  tasks,
  mode,
  fieldRef,
  actions,
  onMode,
  onSent,
}: {
  thread: CrewThread;
  /** The goal's tasks that can be asked. */
  tasks: readonly CrewTask[];
  mode: ComposeMode;
  fieldRef: RefObject<HTMLTextAreaElement | null>;
  actions: ReturnType<typeof useBoardActions>;
  onMode: (mode: ComposeMode) => void;
  onSent: () => void;
}) {
  const { t } = useTranslation();
  const hintId = useId();
  const key = threadDraftKey(thread.id);
  const text = useReplies((state) => state.drafts[key] ?? '');
  const isTall = useFieldLayout(fieldRef, text);
  const words = text.trim();
  const isTooLong = Array.from(words).length > MAX_CREW_POST_CHARS;
  const isSending = actions.running !== null;
  const canSend = words !== '' && !isTooLong && !isSending;
  const opener = openerOf(thread);
  const asker = opener ? posterName(opener.by, t) : '';
  const target =
    mode.kind === 'ask' ? (mode.to.kind === 'lead' ? t('crew.lead.name') : mode.to.name) : '';

  const send = async () => {
    if (!canSend) return;
    const said = await (mode.kind === 'decide'
      ? actions.settle(
          { thread: thread.id, to: 'decided', text: words },
          t('crew.board.said.decided'),
        )
      : actions.post(
          {
            goal: thread.goal,
            thread: thread.id,
            kind: mode.kind === 'ask' ? 'question' : 'answer',
            ...(mode.kind === 'ask' && mode.to.kind === 'task' ? { to: [mode.to.task] } : {}),
            ...(mode.kind === 'ask' && mode.to.kind === 'lead' ? { isToLead: true } : {}),
            text: words,
          },
          t('crew.board.said.posted'),
        ));
    if (!said) return;
    setDraft(key, '');
    onMode(REPLY);
    onSent();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (isComposing(event)) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      if (mode.kind !== 'reply') onMode(REPLY);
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
        ? t('crew.board.compose.askPlaceholder', { name: spacedName(target) })
        : t('crew.board.compose.replyPlaceholder'),
  );
  const hint = tightenPunctuation(
    isTooLong
      ? t('crew.board.compose.tooLong', { count: MAX_CREW_POST_CHARS })
      : mode.kind === 'decide'
        ? t('crew.board.compose.decideHint')
        : mode.kind === 'ask'
          ? t('crew.board.compose.askHint', { name: spacedName(target) })
          : asker && opener?.by.kind !== 'you'
            ? t('crew.board.compose.replyHint', { name: spacedName(asker) })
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
                : tightenPunctuation(t('crew.board.compose.asking', { name: spacedName(target) }))}
            </span>
            <Button
              className={styles.modeClose}
              aria-label={t('crew.board.compose.backToReply')}
              onPress={() => {
                onMode(REPLY);
                fieldRef.current?.focus({ preventScroll: true });
              }}
            >
              <X aria-hidden="true" />
            </Button>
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
