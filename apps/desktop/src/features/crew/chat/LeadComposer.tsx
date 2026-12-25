import { X } from 'lucide-react';
import {
  type ChangeEvent,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { Dialog, Popover } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import chat from '@/features/claudeChat/Composer.module.css';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { imageExtension, MAX_PROMPT_CHARS } from '@/features/claudeChat/composerFiles';
import {
  addDraftImages,
  readDraft,
  removeDraftImage,
  setDraftText,
  useDraft,
} from '@/features/claudeChat/draft/draftStore';
import { imageUrl } from '@/features/claudeChat/kit/imageBlobs';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { MentionMenu } from '@/features/claudeChat/mention/MentionMenu';
import {
  type MentionGroups,
  type TextAt,
  useMentionMenu,
  withMentionStart,
} from '@/features/claudeChat/mention/useMentionMenu';
import { PlusMenu } from '@/features/claudeChat/PlusMenu';
import { takesCommands } from '@/features/claudeChat/provider';
import { SendControls } from '@/features/claudeChat/SendControls';
import { isAgentCommand } from '@/features/claudeChat/slash/agentCommand';
import { slashRoute } from '@/features/claudeChat/slashRoutes';
import { UsagePanel } from '@/features/claudeChat/UsageMeter';
import usage from '@/features/claudeChat/UsageMeter.module.css';
import { useComposition } from '@/features/claudeChat/useComposition';
import { useFieldLayout } from '@/features/claudeChat/useFieldLayout';
import { useSendHold } from '@/features/claudeChat/useSendHold';
import * as daemon from '@/features/claudeChat/viewer/daemonChat';
import { VoiceMic } from '@/features/voice/VoiceMic';
import type { CrewGoal, CrewProject } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { providerOfWorker } from '../model/workers';
import { screenImages } from '../task/steerImages';
import { showPane } from './chatPane';
import { NEW_GOAL_BOX, useLeadFocusTarget } from './focusLead';
import { leadSlashOf } from './leadSlash';
import { StopWithTasks } from './StopWithTasks';
import { leadCard } from './TalkRows';
import { useCrewMentions } from './useCrewMentions';
import { useLeadDrop } from './useLeadDrop';
import { useSendGoal } from './useSendGoal';

export type ComposerTarget =
  /** A goal's conversation, under the chat's key for it. */
  | { kind: 'chat'; chatKey: string; goal: CrewGoal }
  /** A goal to start: what is sent becomes its first message. */
  | {
      kind: 'start';
      draftKey: string;
      isPending: boolean;
      /** Why no goal can start now (the project has no 駕駛員), said in the box. */
      blocked?: string;
      onStart: () => void;
    };

/**
 * The box under 駕駛員's conversation, the account chat's own message box (its classes, ＋, the `@`
 * list and Send) without what is set elsewhere: no model, effort or mode under it. `@` names the
 * project's members first, then the conversation's files; a goal nothing runs has no conversation
 * to list files from. Words and pictures go to 駕駛員 at once, whether its conversation runs or not
 * (`useSendGoal`); what its agent takes for a command goes into the conversation itself. While
 * 駕駛員's turn runs, a second choice beside Stop stops the goal's tasks with it.
 */
export function LeadComposer({
  project,
  target,
}: {
  project: CrewProject;
  target: ComposerTarget;
}) {
  const { t } = useTranslation();
  const key = target.kind === 'chat' ? target.chatKey : target.draftKey;
  const lead =
    target.kind === 'chat'
      ? (target.goal.lead ?? target.goal.waiting?.worker)
      : leadCard(project, null);
  const provider = lead && providerOfWorker(lead.worker);
  const hasCommands = takesCommands(provider);
  const { text, images } = useDraft(key);
  const field = useRef<HTMLTextAreaElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  // The conversation's own usage and MCP panel, which `/mcp` and `/usage` open here.
  const [panel, setPanel] = useState<'usage' | 'mcp' | null>(null);
  // Where the caret goes once a mention is in the field.
  const caret = useRef<number | null>(null);
  const sendHold = useSendHold();
  const isSending = useRef(false);
  const isWorking = useChatStore((state) =>
    target.kind === 'chat' ? state.chats[target.chatKey]?.isRunning === true : false,
  );
  const waiting = useChatStore((state) =>
    target.kind === 'chat' ? (state.chats[target.chatKey]?.waiting.length ?? 0) : 0,
  );
  // A conversation that runs and is watched: one whose lead's Linux stopped is not.
  const isLive = useChatStore(
    (state) =>
      target.kind === 'chat' &&
      target.goal.chat !== undefined &&
      state.chats[target.chatKey]?.phase === 'active',
  );
  const isOpen = target.kind === 'chat' || (!target.isPending && target.blocked === undefined);
  const isPending = target.kind === 'start' && target.isPending;
  const hasDraft = text.length > 0 || images.length > 0;
  const hasContent = text.trim() !== '' || images.length > 0;
  // What only the conversation itself takes.
  const needsChat = target.kind === 'chat' && isAgentCommand(provider, text);
  const canSend = isOpen && !isPending && hasContent && (!needsChat || isLive);
  const sendGoal = useSendGoal(target.kind === 'chat' ? target.goal : null, key);
  // An input method holds the field's text until it is done with it.
  const composition = useComposition(key, text);
  const isTall = useFieldLayout(field, composition.shown);
  useLeadFocusTarget(field, target.kind === 'chat' ? target.goal.id : NEW_GOAL_BOX);

  const people = useCrewMentions(project);
  const groups: MentionGroups = {
    extra: { label: t('crew.composer.members'), items: people },
    files: isLive ? { label: t('crew.composer.files') } : null,
    emptyText: t(isLive ? 'crew.composer.mentionEmpty' : 'crew.composer.mentionEmptyMember'),
  };
  const setText = (next: string) => setDraftText(key, next);
  const focusField = () => field.current?.focus({ preventScroll: true });
  const insertText = (next: TextAt) => {
    caret.current = next.caret;
    setText(next.text);
  };
  const mention = useMentionMenu(key, field, text, {
    isEnabled: isOpen,
    onInsert: insertText,
    groups,
  });
  const caretIn = (current: string) => field.current?.selectionEnd ?? current.length;

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs whenever the text changes.
  useLayoutEffect(() => {
    const at = caret.current;
    caret.current = null;
    // Moved while an input method has letters there, it would break them off.
    if (at !== null && !composition.isOpen) field.current?.setSelectionRange(at, at);
  }, [text, composition.isOpen]);

  const takesImages = isOpen && !isPending;
  const addImages = (files: readonly Blob[], others = 0) => {
    if (!takesImages) return;
    const { accepted, tooLarge, unsupported } = screenImages(files);
    if (tooLarge > 0) showToast({ title: t('chat.image.tooLarge'), tone: 'warn' });
    if (unsupported + others > 0) {
      showToast({ title: t('crew.composer.unsupported'), tone: 'warn' });
    }
    const pending = accepted.map((file) => ({
      id: crypto.randomUUID(),
      ext: imageExtension(file.type) ?? 'png',
      file,
      preview: imageUrl(file),
    }));
    if (pending.length > 0 && addDraftImages(key, pending) > 0) {
      showToast({ title: t('chat.image.tooMany'), tone: 'warn' });
    }
  };

  const isDropping = useLeadDrop(box, takesImages, (dropped) => {
    if (dropped.unreadable > 0) showToast({ title: t('crew.box.unreadable'), tone: 'warn' });
    addImages(dropped.files, dropped.unsupported);
    focusField();
  });

  const deliver = async () => {
    if (target.kind !== 'chat') return;
    const typed = readDraft(key).text.trim();
    const slash = hasCommands && images.length === 0 ? leadSlashOf(typed) : 'send';
    const outcome = await daemon.sendDraft(target.chatKey, false);
    // A menu opens in the terminal: the conversation turns to it to answer it (the engine does so
    // itself for the commands it knows draw there).
    if (slash === 'terminal' && outcome === 'sent' && slashRoute(typed) !== 'terminal') {
      showPane(target.chatKey, 'terminal');
    }
    if (outcome === 'sent' || outcome === 'queued') {
      const name = target.goal.lead?.name ?? t('crew.lead.name');
      announce(t('crew.composer.sent', { name }));
    } else if (outcome === 'full') {
      showToast({ title: t('crew.composer.queueFull'), tone: 'warn' });
    } else if (outcome === 'kept') {
      showToast({ title: t('crew.composer.notSent'), tone: 'warn' });
    }
  };

  const send = async () => {
    if (isSending.current) return;
    if (needsChat && !isLive) showToast({ title: t('crew.composer.needsChat'), tone: 'warn' });
    if (!canSend) return;
    if (target.kind === 'start') {
      target.onStart();
      return;
    }
    const typed = readDraft(key).text.trim();
    if (hasCommands && images.length === 0 && leadSlashOf(typed) === 'panel') {
      // The app answers it, and the panel keeps the keyboard: nothing goes into the terminal to
      // hold it with a menu.
      setPanel(typed.startsWith('/mcp') ? 'mcp' : 'usage');
      setText('');
      return;
    }
    // Stop stays away a moment after the box empties, out of reach of a second click.
    if (!needsChat) {
      void sendHold.hold(sendGoal());
      focusField();
      return;
    }
    isSending.current = true;
    try {
      await sendHold.hold(deliver());
    } finally {
      isSending.current = false;
      focusField();
    }
  };

  /** Takes up what the field holds; `isDone` once no input method has letters in it. */
  const takeTyped = (element: HTMLTextAreaElement, isDone: boolean) => {
    composition.take(element, isDone);
    mention.track();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter while composing Chinese confirms the candidate; it doesn't send.
    if (isComposing(event)) return;
    if (mention.onKeyDown(event)) return;
    if (event.key !== 'Enter' || event.shiftKey) return;
    event.preventDefault();
    void send();
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = Array.from(event.clipboardData.files).filter((file) =>
      file.type.startsWith('image/'),
    );
    if (files.length === 0) return;
    event.preventDefault();
    addImages(files);
  };

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    addImages(Array.from(event.target.files ?? []));
    event.target.value = '';
  };

  // The whole box is the text field, except for the controls in it.
  const onFrameMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    const element = event.target as HTMLElement;
    if (!event.currentTarget.contains(element)) return;
    if (element.closest('button, textarea, input, img')) return;
    event.preventDefault();
    focusField();
  };

  const placeholder =
    target.kind === 'start'
      ? (target.blocked ?? t('crew.composer.startPlaceholder'))
      : t('crew.composer.placeholder');
  const dropHint = t('chat.drop.hint');

  return (
    <div ref={frame} className={chat.frame}>
      {target.kind === 'chat' && (
        <Popover
          triggerRef={frame}
          isOpen={panel !== null}
          onOpenChange={(isOpen) => !isOpen && setPanel(null)}
          placement="top end"
          offset={10}
          className={usage.popover}
        >
          <Dialog className={usage.panel} aria-label={t('chat.usage.title')}>
            {({ close }) => (
              <UsagePanel tabId={target.chatKey} onClose={close} opensMcp={panel === 'mcp'} />
            )}
          </Dialog>
        </Popover>
      )}
      <div ref={box} className={chat.box}>
        <div className={chat.anchor}>
          <MentionMenu mention={mention} />
          {/* biome-ignore lint/a11y/noStaticElementInteractions: a larger target for the field inside. */}
          <div
            className={chat.input}
            data-field-row
            data-tall={isTall || undefined}
            data-held={isPending || undefined}
            data-drop={isDropping || undefined}
            onMouseDown={onFrameMouseDown}
          >
            {images.length > 0 && (
              <ul className={chat.images} aria-label={t('chat.image.attached')}>
                {images.map((image) => (
                  <li key={image.id} className={chat.image}>
                    <img src={image.preview} alt={t('chat.image.preview')} />
                    {!isPending && (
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
            <PlusMenu
              isDisabled={!takesImages}
              onImages={() => picker.current?.click()}
              onMention={() => {
                const next = withMentionStart(text, caretIn(text));
                mention.note(next);
                insertText(next);
              }}
              mentionLabel={t(
                isLive ? 'crew.composer.mentionAdd' : 'crew.composer.mentionAddMember',
              )}
              onDone={focusField}
            />
            <div className={chat.slot}>
              <textarea
                ref={field}
                className={chat.field}
                rows={1}
                maxLength={MAX_PROMPT_CHARS}
                value={composition.shown}
                placeholder={isDropping ? dropHint : placeholder}
                disabled={!isOpen && text === ''}
                readOnly={isPending}
                // Prompts carry commands and paths: macOS must not capitalize or correct them.
                spellCheck={false}
                autoCapitalize="off"
                autoComplete="off"
                autoCorrect="off"
                aria-label={
                  target.kind === 'start' ? t('crew.composer.startLabel') : t('crew.composer.label')
                }
                {...mention.fieldProps}
                onCompositionStart={(event) => {
                  composition.begin(event.currentTarget);
                  mention.fieldProps.onCompositionStart();
                }}
                onCompositionEnd={(event) => {
                  mention.fieldProps.onCompositionEnd();
                  takeTyped(event.currentTarget, true);
                }}
                onChange={(event) => takeTyped(event.target, !composition.isOpen)}
                onKeyDown={onKeyDown}
                onPaste={onPaste}
              />
            </div>
            <VoiceMic draftKey={key} field={field} onPut={insertText} />
            {target.kind === 'chat' && isWorking && !hasDraft && !sendHold.isHolding && (
              <StopWithTasks goal={target.goal} />
            )}
            <SendControls
              tabId={key}
              isWorking={isWorking}
              hasDraft={hasDraft}
              isHolding={sendHold.isHolding}
              waiting={waiting}
              isFull={false}
              canSend={canSend}
              atOnce={
                target.kind === 'chat' ? { stopHint: t('crew.composer.stopHint') } : undefined
              }
              onSend={() => void send()}
            />
            {isDropping && hasDraft && (
              <span className={chat.dropHint} aria-hidden="true">
                {dropHint}
              </span>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
