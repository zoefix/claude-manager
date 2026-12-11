import { CheckCheck, CircleAlert, Clock, Plus, X } from 'lucide-react';
import {
  type ChangeEvent,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import chat from '@/features/claudeChat/Composer.module.css';
import { imageExtension } from '@/features/claudeChat/composerFiles';
import {
  addDraftImages,
  removeDraftImage,
  setDraftText,
  useDraft,
} from '@/features/claudeChat/draft/draftStore';
import { ChatIconButton } from '@/features/claudeChat/kit/ChatButton';
import { DROP_OWNER } from '@/features/claudeChat/kit/dropOwner';
import { ICON } from '@/features/claudeChat/kit/icons';
import { imageUrl } from '@/features/claudeChat/kit/imageBlobs';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useFieldLayout } from '@/features/claudeChat/useFieldLayout';
import { VoiceMic } from '@/features/voice/VoiceMic';
import type { CrewTask } from '@/ipc/types';
import { shortcutLabel } from '@/lib/platform';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { useTaskChange } from '../crewMutations';
import { useRefusal } from '../useRefusal';
import { type SteerAction, type SteerChoice, SteerControls } from './SteerControls';
import { MAX_MESSAGE_BYTES, screenImages, utf8Length } from './steerImages';
import styles from './TaskComposer.module.css';
import { expectedDelivery, type Receipt, receiptOf } from './taskModel';
import { useSteerDrop } from './useSteerDrop';
import { taskDraftKey, useTaskSend } from './useTaskSend';

const SEND_KEYS = '↩';
const URGENT_KEYS = '⌘↩';
/** Right after a send the button stays Send a moment: a second click must not stop the task. */
const SETTLE_MS = 900;
/** A receipt gives way to the quiet hint after this long. */
const RECEIPT_MS = 8000;
/** The counter shows once a message comes this close to the limit. */
const NEAR_LIMIT = 0.8;

/**
 * The message box under a task, the chat's own in look and keys: what is written reaches the
 * member in any state, and the line under the box says when, then what happened to it. While the
 * task works, a second way to send interrupts it. Over a question it writes the answer.
 */
export function TaskComposer({
  task,
  answering,
  isAnswerPending = false,
  fieldRef,
  onAnswer,
  onStop,
  isStopping,
}: {
  task: CrewTask;
  /** What is written answers the task's question. */
  answering: boolean;
  isAnswerPending?: boolean;
  fieldRef: RefObject<HTMLTextAreaElement | null>;
  onAnswer: (answer: string, done: () => void) => void;
  onStop: () => void;
  isStopping: boolean;
}) {
  const { t } = useTranslation();
  const key = taskDraftKey(task.id);
  const { text, images } = useDraft(key);
  const name = spacedName(task.memberName);
  const frame = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const hintId = useId();
  const sending = useTaskSend();
  const isSending =
    (sending.isPending && sending.variables?.task.id === task.id) || isAnswerPending;
  const message = text.trim();
  const bytes = utf8Length(message);
  const isTooLong = bytes > MAX_MESSAGE_BYTES;
  const hasContent = message !== '' || (images.length > 0 && !answering);
  const canSend = !isSending && !isTooLong && hasContent;
  const isTall = useFieldLayout(fieldRef, text);
  const isWorking = task.state === 'working';

  const [receipt, setReceipt] = useState<Receipt | null>(null);
  useEffect(() => {
    if (!receipt) return;
    const timer = window.setTimeout(() => setReceipt(null), RECEIPT_MS);
    return () => window.clearTimeout(timer);
  }, [receipt]);
  const [isSettling, setIsSettling] = useState(false);
  useEffect(() => {
    if (!isSettling) return;
    const timer = window.setTimeout(() => setIsSettling(false), SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [isSettling]);

  const focusField = () => fieldRef.current?.focus({ preventScroll: true });
  // Where the caret goes once dictated text is in the field.
  const caret = useRef<number | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs whenever the text changes.
  useLayoutEffect(() => {
    const at = caret.current;
    caret.current = null;
    if (at !== null) fieldRef.current?.setSelectionRange(at, at);
  }, [text]);

  const addImages = (files: readonly Blob[], unreadable = 0, others = 0) => {
    const { accepted, tooLarge, unsupported } = screenImages(files);
    const warn = (title: string) => showToast({ title, tone: 'warn' });
    if (tooLarge > 0) warn(t('chat.image.tooLarge'));
    if (unsupported + others > 0) warn(t('crew.composer.unsupported'));
    if (unreadable > 0) warn(t('crew.box.unreadable'));
    if (accepted.length === 0) return;
    const pending = accepted.map((file) => ({
      id: crypto.randomUUID(),
      ext: imageExtension(file.type) ?? 'png',
      file,
      preview: imageUrl(file),
    }));
    if (addDraftImages(key, pending) > 0) warn(t('chat.image.tooMany'));
  };
  const takesImages = !answering && !isSending;
  const isDropping = useSteerDrop(frame, takesImages, (dropped) => {
    addImages(dropped.files, dropped.unreadable, dropped.unsupported);
  });

  const send = (interrupt: boolean) => {
    if (!canSend) return;
    if (answering) {
      onAnswer(message, () => {
        setDraftText(key, '');
        focusField();
      });
      return;
    }
    setReceipt(null);
    sending.mutate(
      { task, interrupt },
      {
        onSuccess: (sent) => {
          const next = receiptOf(sent);
          setReceipt(next);
          setIsSettling(true);
          announce(
            tightenPunctuation(t(`crew.receipt.${next.isFailed ? 'failed' : next.when}`, { name })),
          );
          focusField();
        },
      },
    );
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter while composing Chinese confirms the candidate; it doesn't send.
    if (isComposing(event)) return;
    if (event.key !== 'Enter' || event.shiftKey) return;
    event.preventDefault();
    send(isWorking && (event.metaKey || event.ctrlKey));
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(event.clipboardData.files).filter((file) =>
      file.type.startsWith('image/'),
    );
    if (files.length === 0) return;
    event.preventDefault();
    if (takesImages) addImages(files);
  };

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    addImages(Array.from(event.target.files ?? []));
    event.target.value = '';
  };

  // The whole box is the text field, except for the controls in it.
  const onFrameMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    if (!event.currentTarget.contains(target)) return;
    if (target.closest('button, textarea, input, img')) return;
    event.preventDefault();
    focusField();
  };

  const expected = expectedDelivery(task);
  const isStop = isWorking && !hasContent && !isSettling;
  const action: SteerAction = isStop
    ? { kind: 'stop', label: t('crew.task.stop'), isDisabled: isStopping, onPress: onStop }
    : {
        kind: 'send',
        label: answering ? t('crew.question.send') : t('chat.send'),
        description: answering ? undefined : t(`crew.hint.${expected}`),
        keys: SEND_KEYS,
        isDisabled: !canSend,
        onPress: () => send(false),
      };
  const choices: SteerChoice[] | undefined =
    isWorking && !answering && !isStop
      ? [
          {
            id: 'later',
            label: t('chat.send'),
            description: t(`crew.hint.${expected}`),
            keys: SEND_KEYS,
            onPress: () => send(false),
          },
          {
            id: 'interrupt',
            label: t('crew.box.interrupt'),
            description: t('crew.box.interruptHint'),
            keys: shortcutLabel(URGENT_KEYS),
            onPress: () => send(true),
          },
        ]
      : undefined;

  return (
    <div ref={frame} className={chat.frame} {...{ [DROP_OWNER]: '' }}>
      <div className={chat.box}>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: a larger target for the field inside. */}
        <div
          className={chat.input}
          data-field-row
          data-tall={isTall || undefined}
          data-held={isSending || undefined}
          data-drop={isDropping || undefined}
          onMouseDown={onFrameMouseDown}
        >
          {images.length > 0 && !answering && (
            <ul className={chat.images} aria-label={t('chat.image.attached')}>
              {images.map((image) => (
                <li key={image.id} className={chat.image}>
                  <img src={image.preview} alt={t('chat.image.preview')} />
                  {!isSending && (
                    <button
                      type="button"
                      className={chat.removeImage}
                      aria-label={t('chat.image.remove')}
                      onClick={() => removeDraftImage(key, image.id)}
                    >
                      <X size={11} strokeWidth={2} aria-hidden="true" />
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )}
          <input
            ref={picker}
            type="file"
            accept="image/png,image/jpeg,image/gif,image/webp"
            multiple
            hidden
            onChange={onPick}
          />
          <ChatIconButton
            label={t('chat.image.add')}
            icon={<Plus {...ICON} />}
            isDisabled={!takesImages}
            onPress={() => picker.current?.click()}
          />
          <div className={chat.slot}>
            <textarea
              ref={fieldRef}
              className={chat.field}
              rows={1}
              value={text}
              readOnly={isSending}
              // Messages carry commands and paths: macOS must not capitalize or correct them.
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              autoCorrect="off"
              placeholder={
                isDropping
                  ? t('chat.drop.hint')
                  : tightenPunctuation(
                      t(answering ? 'crew.question.placeholder' : 'crew.box.placeholder', { name }),
                    )
              }
              aria-label={tightenPunctuation(
                t(answering ? 'crew.question.label' : 'crew.box.label', { name }),
              )}
              aria-describedby={hintId}
              aria-invalid={isTooLong || undefined}
              onChange={(event) => setDraftText(key, event.target.value)}
              onKeyDown={onKeyDown}
              onPaste={onPaste}
            />
          </div>
          <VoiceMic
            draftKey={key}
            field={fieldRef}
            onPut={(next) => {
              caret.current = next.caret;
              setDraftText(key, next.text);
            }}
          />
          <SteerControls action={action} choices={choices} />
          {isDropping && (text !== '' || images.length > 0) && (
            <span className={chat.dropHint} aria-hidden="true">
              {t('chat.drop.hint')}
            </span>
          )}
        </div>
      </div>
      <p
        id={hintId}
        className={styles.hint}
        data-tone={isTooLong || receipt?.isFailed ? 'danger' : receipt ? 'ok' : undefined}
      >
        {isTooLong ? (
          <span className={styles.hintText}>{t('crew.box.tooLong')}</span>
        ) : receipt ? (
          <span key={receipt.id} className={styles.receipt} data-receipt={receipt.when}>
            {receipt.isFailed ? (
              <CircleAlert aria-hidden="true" />
            ) : receipt.when === 'turn_end' || receipt.when === 'with_start' ? (
              <Clock aria-hidden="true" />
            ) : (
              <CheckCheck aria-hidden="true" />
            )}
            <span className={styles.hintText}>
              {tightenPunctuation(
                t(`crew.receipt.${receipt.isFailed ? 'failed' : receipt.when}`, { name }),
              )}
            </span>
          </span>
        ) : (
          <span className={styles.hintText}>
            {answering ? t('crew.question.hint') : t(`crew.hint.${expected}`)}
          </span>
        )}
        {bytes > MAX_MESSAGE_BYTES * NEAR_LIMIT && (
          <span className={styles.counter}>
            {(bytes / 1024).toFixed(1)} / {MAX_MESSAGE_BYTES / 1024} KB
          </span>
        )}
      </p>
    </div>
  );
}

/** Answers a task's question, once at a time. */
export function useAnswer(task: CrewTask) {
  const refuse = useRefusal();
  const answer = useTaskChange('crew.answer');
  return {
    isPending: answer.isPending,
    answer(words: string, done?: () => void) {
      const { question } = task;
      if (!question || answer.isPending || words.trim() === '') return;
      answer.mutate(
        { task: task.id, question: question.id, answer: words.trim() },
        { onSuccess: () => done?.(), onError: refuse },
      );
    },
  };
}
