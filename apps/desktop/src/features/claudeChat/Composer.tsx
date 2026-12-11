import { File as FileIcon, X } from 'lucide-react';
import {
  type ChangeEvent,
  type ClipboardEvent,
  type KeyboardEvent,
  type MouseEvent,
  useEffect,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import { useTranslation } from 'react-i18next';
import { isBrowsingConversations } from '@/features/terminal/listFocus';
import { VoiceMic } from '@/features/voice/VoiceMic';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import type { Draft } from './branch/branchActions';
import styles from './Composer.module.css';
import { isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import {
  imageExtension,
  MAX_FILE_BYTES,
  MAX_FILES,
  MAX_IMAGE_BYTES,
  MAX_IMAGES,
  MAX_PROMPT_CHARS,
  type NamedFile,
  type PendingFile,
  type PendingImage,
} from './composerFiles';
import { type SendOutcome, sendDraft as sendTabDraft } from './composerSend';
import {
  addDraftFiles,
  addDraftImages,
  asDraft,
  forgetDraft,
  readDraft,
  removeDraftFile,
  removeDraftImage,
  setDraftText,
  useDraft,
} from './draft/draftStore';
import { ICON_SM } from './kit/icons';
import { imageUrl } from './kit/imageBlobs';
import { isComposing } from './kit/isComposing';
import { registerMessageBox } from './kit/messageBox';
import { cycleMode } from './ModePicker';
import { addInTurn, arrivingIn, readHandedOver } from './mention/arrivals';
import { MentionMenu } from './mention/MentionMenu';
import { insertAtCaret } from './mention/mentions';
import { useFileDrop } from './mention/useFileDrop';
import { type TextAt, useMentionMenu, withMentionStart } from './mention/useMentionMenu';
import { PlusMenu } from './PlusMenu';
import { type FooterPanel, PromptFooter } from './PromptFooter';
import { trackTakeBack, WaitingList } from './queue/WaitingList';
import { discard, MAX_WAITING, sendNow, takeBack, takeBackAll } from './queue/waitingQueue';
import { SendControls } from './SendControls';
import { SlashMenu, useSlashMenu } from './SlashMenu';
import { slashRoute } from './slashRoutes';
import { isCut, SuggestionGhost } from './suggestion/SuggestionGhost';
import { useSuggestion } from './suggestion/useSuggestion';
import { useFieldLayout } from './useFieldLayout';
import { useSendHold } from './useSendHold';
import { useUltracodeFlash } from './useUltracodeFlash';
import { WorktreeNote } from './worktree/WorktreeNote';
import { dismissLaunchError, focusWorktreeName } from './worktree/worktreeActions';
import { launchInWorktree, waitForPrompt, worktreeToStart } from './worktree/worktreeLaunch';

export interface ComposerHandle {
  /** Puts text in the box and the cursor after it, for the person to edit or send. */
  fill(text: string): void;
  /** Adds images, as if pasted. */
  attach(images: readonly Blob[]): void;
  /** Adds files, as if pasted. */
  attachFiles(files: readonly NamedFile[]): void;
  /** What is in the box now, left where it is. */
  read(): Draft;
  focus(): void;
  /**
   * Shows a draft that was sent from another tab and sends it once this session's prompt can
   * take it. If the prompt never shows, or sending fails, it stays in the box, unsent.
   */
  sendDraft(draft: Draft): Promise<void>;
}

function waitingCount(tabId: string): number {
  return useChatStore.getState().chats[tabId]?.waiting.length ?? 0;
}

/** What a picker or a paste gave, each by its name. */
function named(files: Iterable<File>): NamedFile[] {
  return Array.from(files, (file) => ({ name: file.name, file }));
}

/**
 * The message box: what waits to be sent on top, then ＋, the text, and Stop and Send; under the
 * box, outside it, the folder, the worktree, model and effort, mode and usage. What is in it
 * belongs to the tab (draft/draftStore), so it outlives this view.
 */
export function Composer({ tabId, ref }: { tabId: string; ref?: React.Ref<ComposerHandle> }) {
  const { t } = useTranslation();
  const { text, images, files } = useDraft(tabId);
  const isWorking = useChatStore((state) => isBusy(state.chats[tabId]));
  const isActive = useChatStore((state) => state.chats[tabId]?.phase === 'active');
  const waiting = useChatStore((state) => state.chats[tabId]?.waiting.length ?? 0);
  const [isSending, setIsSending] = useState(false);
  const sendHold = useSendHold();
  // A draft sent from another tab waits here, shown but not to be changed, for its prompt.
  const [isHeld, setIsHeld] = useState(false);
  const [panel, setPanel] = useState<FooterPanel>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  // Where the caret goes once text taken back from the waiting list is in the field.
  const caret = useRef<number | null>(null);
  // What the box held when entries were taken back: their text comes once the daemon lets them go.
  const backOver = useRef<string | null>(null);
  const slash = useSlashMenu(tabId, isHeld ? '' : text);
  const isFlashing = useUltracodeFlash(tabId);
  const suggestionHint = useId();
  const suggestionLine = useRef<HTMLSpanElement>(null);

  const setText = (next: string) => setDraftText(tabId, next);
  const focusField = () => field.current?.focus({ preventScroll: true });
  const insertText = (next: TextAt) => {
    caret.current = next.caret;
    setText(next.text);
  };
  const mention = useMentionMenu(tabId, field, text, {
    isEnabled: isActive && !isHeld,
    onInsert: insertText,
  });
  /** Puts `next` in the box, the caret where it says. */
  const typeAtCaret = (next: TextAt) => {
    mention.note(next);
    insertText(next);
  };
  const readContents = () => asDraft(readDraft(tabId));

  useImperativeHandle(ref, () => ({
    fill(next) {
      setText(next);
      focusField();
    },
    attach(blobs) {
      addImages(blobs);
    },
    attachFiles(added) {
      addFiles(added);
    },
    read: readContents,
    focus: focusField,
    async sendDraft(draft) {
      const held = accept(draft.images.slice(0, MAX_IMAGES));
      if (draft.text.trim() === '' && held.length === 0 && draft.files.length === 0) return;
      forgetDraft(tabId);
      setText(draft.text);
      addDraftImages(tabId, held);
      addDraftFiles(tabId, draft.files);
      setIsHeld(true);
      if (await waitForPrompt(tabId)) await deliver();
      setIsHeld(false);
    },
  }));

  useEffect(() => {
    const element = field.current;
    if (!element) return;
    const forget = registerMessageBox(tabId, element);
    // A draft kept from before this view opened goes on where it ended.
    element.setSelectionRange(element.value.length, element.value.length);
    // Not while the keys move through the conversation list: they stay there.
    if (!isBrowsingConversations()) element.focus({ preventScroll: true });
    return forget;
  }, [tabId]);

  const isTall = useFieldLayout(field, text);

  useLayoutEffect(() => {
    const before = backOver.current;
    backOver.current = null;
    if (before !== null && text.length > before.length && text.endsWith(before)) {
      const added = text.length - before.length;
      caret.current = before === '' ? added : added - 1;
    }
    const at = caret.current;
    caret.current = null;
    if (at !== null) field.current?.setSelectionRange(at, at);
  }, [text]);

  /** The images among `blobs` the box can take, each with a preview. */
  const accept = (blobs: readonly Blob[]): PendingImage[] => {
    const accepted: PendingImage[] = [];
    for (const file of blobs) {
      const ext = imageExtension(file.type);
      if (!ext) continue;
      if (file.size > MAX_IMAGE_BYTES) {
        showToast({ title: t('chat.image.tooLarge'), tone: 'warn' });
        continue;
      }
      accepted.push({ id: crypto.randomUUID(), ext, file, preview: imageUrl(file) });
    }
    return accepted;
  };

  const addImages = (blobs: readonly Blob[]) => {
    const accepted = accept(blobs);
    if (accepted.length > 0 && addDraftImages(tabId, accepted) > 0) {
      showToast({ title: t('chat.image.tooMany'), tone: 'warn' });
    }
  };

  const addFiles = (incoming: readonly NamedFile[]) => {
    const accepted: PendingFile[] = [];
    for (const { name, file } of incoming) {
      if (file.size > MAX_FILE_BYTES) {
        showToast({ title: t('chat.file.tooLarge'), tone: 'warn' });
        continue;
      }
      accepted.push({ id: crypto.randomUUID(), name: name || 'file', file });
    }
    if (accepted.length > 0 && addDraftFiles(tabId, accepted) > 0) {
      showToast({ title: t('chat.file.tooMany'), tone: 'warn' });
    }
  };

  const attachmentCount = () => {
    const draft = readDraft(tabId);
    return draft.images.length + draft.files.length;
  };

  /**
   * Photos as photos, anything else as a file, each kind in the order it came. False when the box
   * left some out, having said why.
   */
  const attachAll = (incoming: readonly NamedFile[]) => {
    const isPhoto = ({ file }: NamedFile) => imageExtension(file.type) !== null;
    const before = attachmentCount();
    addImages(incoming.filter(isPhoto).map(({ file }) => file));
    addFiles(incoming.filter((each) => !isPhoto(each)));
    return attachmentCount() - before === incoming.length;
  };

  /** What a paste or the picker gave: read at once, then attached. */
  const attachHandedOver = (incoming: readonly NamedFile[]) => {
    if (incoming.length === 0) return;
    addInTurn(tabId, readHandedOver(incoming), attachAll, (count, first) => {
      showToast({
        title: t('chat.drop.refusedTitle', { count }),
        description: first && t('chat.file.unreadable', { name: first.name }),
        tone: 'warn',
      });
    });
  };

  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const pasted = named(event.clipboardData.files);
    if (pasted.length === 0) return;
    // Else the textarea would take the file's name or path as text.
    event.preventDefault();
    if (!isHeld) attachHandedOver(pasted);
  };

  const onPick = (event: ChangeEvent<HTMLInputElement>) => {
    attachHandedOver(named(event.target.files ?? []));
    event.target.value = '';
  };

  const caretIn = (current: string) => field.current?.selectionEnd ?? current.length;

  const isDropping = useFileDrop(tabId, box, {
    isEnabled: isActive && !isHeld,
    // As after a paste, the words about what was dropped can be typed at once.
    onTaken: focusField,
    onAttach: attachAll,
    // Typed once reading showed the folders, maybe before the field shows what was typed last.
    onMentions: (mentions) => {
      const current = readDraft(tabId).text;
      const at = field.current ? (caret.current ?? caretIn(current)) : current.length;
      typeAtCaret(insertAtCaret(current, at, mentions));
    },
  });

  const trimmed = text.trim();
  const hasAttachments = images.length > 0 || files.length > 0;
  const hasContent = trimmed.length > 0 || hasAttachments;
  // Commands are never held, so a full list stops only messages.
  const isFull = waiting >= MAX_WAITING && !trimmed.startsWith('/');
  const canSend = !isSending && !isHeld && hasContent && !isFull;
  const hasDraft = text.length > 0 || hasAttachments;
  useEffect(() => {
    useChatStore.getState().setHasDraft(tabId, hasDraft);
  }, [tabId, hasDraft]);

  const takeSuggestion = (next: string) => {
    caret.current = next.length;
    setText(next);
    announce(t('chat.suggestion.taken'));
  };
  const suggestion = useSuggestion(tabId, {
    isOffered: isActive && !hasDraft && !isWorking && !isHeld && !isDropping && !isSending,
    onTake: takeSuggestion,
    onSend: (next, now) => {
      // Words the box cut off are not sent unseen: they go in the box to be read first.
      if (isCut(suggestionLine.current)) {
        takeSuggestion(next);
        return;
      }
      setText(next);
      void send(now);
    },
  });

  /** Commands the view can answer itself never make the person leave it. */
  const answerInView = (typed: string, isWithAttachments: boolean): boolean => {
    if (isWithAttachments) return false;
    const route = slashRoute(typed);
    if (route === 'model') setPanel('model');
    else if (route === 'usage' || route === 'context') setPanel('usage');
    else return false;
    setText('');
    return true;
  };

  /** Sends the tab's draft, or puts it in the waiting list while Claude is busy. */
  const deliver = async (now = false): Promise<SendOutcome> => {
    const outcome = await sendTabDraft(tabId, now ? { now } : undefined);
    const count = waitingCount(tabId);
    if (outcome === 'queued' && count > 0) announce(t('chat.queue.queued', { count }));
    if (outcome === 'full') showToast({ title: t('chat.queue.full'), tone: 'warn' });
    return outcome;
  };

  const send = async (now = false) => {
    if (isSending || isHeld) return;
    // What was dropped or pasted just before may still be being read: it goes with this message.
    const arriving = arrivingIn(tabId);
    if (arriving) {
      setIsSending(true);
      const isAllIn = await arriving;
      setIsSending(false);
      // Not without one of them: a notice says why, and the person decides what to send.
      if (!isAllIn) {
        focusField();
        return;
      }
    }
    // Read as it is now: a suggestion taken with Enter is in the draft, not yet in this render.
    const draft = readDraft(tabId);
    const typed = draft.text.trim();
    const isWithAttachments = draft.images.length > 0 || draft.files.length > 0;
    if (typed === '' && !isWithAttachments) {
      // Nothing typed: send now still ends the turn, or hands a failed message over again.
      if (now && waiting > 0) sendNow(tabId);
      return;
    }
    // A message that failed to go can come back to files added since: over the limit together.
    if (draft.files.length > MAX_FILES) {
      showToast({ title: t('chat.file.tooMany'), tone: 'warn' });
      return;
    }
    if (answerInView(typed, isWithAttachments)) return;
    setIsSending(true);
    const start = await worktreeToStart(tabId);
    if (start !== null) {
      setIsSending(false);
      if ('problem' in start) {
        // Nothing is sent: the name field takes the keyboard and says what is wrong.
        focusWorktreeName(tabId);
        return;
      }
      // The conversation moves to a tab whose `claude` starts in the worktree; this one closes.
      if (launchInWorktree(tabId, start.launch, readContents())) forgetDraft(tabId);
      else focusField();
      return;
    }
    // Stop stays away a moment after the box empties, out of reach of a second click.
    const outcome = await sendHold.hold(deliver(now));
    setIsSending(false);
    if (outcome === 'sent') dismissLaunchError(tabId);
    focusField();
  };

  /** The waiting list's own button: what is typed goes along when there is room for it. */
  const sendWaitingNow = () => {
    if (canSend) void send(true);
    else sendNow(tabId);
  };

  /** Moves waiting messages back into the box, the caret after what came back. */
  const restore = (take: () => boolean) => {
    const before = readDraft(tabId).text;
    const { result: isWhole, moved } = trackTakeBack(tabId, take);
    if (!isWhole) showToast({ title: t('chat.queue.noRoom'), tone: 'warn' });
    if (moved === 0) return;
    backOver.current = before;
    announce(t('chat.queue.taken'));
    focusField();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // Enter while composing Chinese confirms the candidate; it doesn't send.
    if (isComposing(event)) return;
    if (suggestion.onKeyDown(event)) return;
    if (mention.onKeyDown(event)) return;
    if (slash.onKeyDown(event, setText)) return;
    const hasModifier = event.metaKey || event.ctrlKey || event.altKey;
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault();
      void send(event.metaKey || event.ctrlKey);
    } else if (
      event.key === 'ArrowUp' &&
      !event.shiftKey &&
      !hasModifier &&
      text === '' &&
      !hasAttachments &&
      waiting > 0 &&
      !isHeld
    ) {
      // As in the terminal: with nothing typed, ↑ brings back what waits, to edit.
      event.preventDefault();
      restore(() => takeBackAll(tabId) === waiting);
    } else if (event.key === 'Tab' && event.shiftKey) {
      event.preventDefault();
      void cycleMode(tabId).then((problem) => {
        if (problem) showToast({ title: t(problem), tone: 'warn' });
      });
    }
  };

  // The whole box is the text field, except for the controls in it.
  const onFrameMouseDown = (event: MouseEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    // Panels that open from the box live elsewhere in the page, but their events still pass here.
    if (!event.currentTarget.contains(target)) return;
    if (target.closest('button, textarea, input, img')) return;
    event.preventDefault();
    focusField();
  };

  return (
    <div className={styles.frame}>
      <WorktreeNote tabId={tabId} />
      <div className={styles.box}>
        <WaitingList
          tabId={tabId}
          onTakeBack={(entryId) => restore(() => takeBack(tabId, entryId))}
          onDiscard={(entryId) => {
            if (trackTakeBack(tabId, () => discard(tabId, entryId)).moved > 0) {
              announce(t('chat.queue.discarded'));
            }
          }}
          onSendNow={sendWaitingNow}
          onEmptied={focusField}
        />
        <div className={styles.anchor}>
          <SlashMenu slash={slash} onPick={setText} />
          <MentionMenu mention={mention} />
          {/* biome-ignore lint/a11y/noStaticElementInteractions: a larger target for the field inside. */}
          <div
            ref={box}
            className={styles.input}
            data-field-row
            data-tall={isTall || undefined}
            data-flash={isFlashing || undefined}
            data-held={isHeld || undefined}
            data-drop={isDropping || undefined}
            onMouseDown={onFrameMouseDown}
          >
            {images.length > 0 && (
              <ul className={styles.images} aria-label={t('chat.image.attached')}>
                {images.map((image) => (
                  <li key={image.id} className={styles.image}>
                    <img src={image.preview} alt={t('chat.image.preview')} />
                    {!isHeld && (
                      <button
                        type="button"
                        className={styles.removeImage}
                        aria-label={t('chat.image.remove')}
                        onClick={() => removeDraftImage(tabId, image.id)}
                      >
                        <X size={11} strokeWidth={2} aria-hidden="true" />
                      </button>
                    )}
                  </li>
                ))}
              </ul>
            )}
            {files.length > 0 && (
              <ul className={styles.files} aria-label={t('chat.file.attached')}>
                {files.map((file) => (
                  <li key={file.id} className={styles.file}>
                    <FileIcon {...ICON_SM} />
                    <span className={styles.fileName} title={file.name}>
                      {file.name}
                    </span>
                    {!isHeld && (
                      <button
                        type="button"
                        className={styles.removeFile}
                        aria-label={t('chat.file.remove', { name: file.name })}
                        onClick={() => {
                          removeDraftFile(tabId, file.id);
                          focusField();
                        }}
                      >
                        <X size={12} strokeWidth={2} aria-hidden="true" />
                      </button>
                    )}
                  </li>
                ))}
              </ul>
            )}
            <input ref={picker} type="file" multiple hidden onChange={onPick} />
            <PlusMenu
              isDisabled={isHeld}
              onImages={() => picker.current?.click()}
              imagesLabel={t('chat.file.add')}
              onMention={() => typeAtCaret(withMentionStart(text, caretIn(text)))}
              onSlash={() => setText('/')}
              onDone={focusField}
            />
            <div className={styles.slot}>
              <textarea
                ref={field}
                className={styles.field}
                rows={1}
                maxLength={MAX_PROMPT_CHARS}
                value={text}
                readOnly={isHeld}
                // Prompts carry commands and paths: macOS must not capitalize or correct them.
                spellCheck={false}
                autoCapitalize="off"
                autoComplete="off"
                autoCorrect="off"
                placeholder={
                  suggestion.text === null
                    ? t(isDropping ? 'chat.drop.hint' : 'chat.placeholder')
                    : undefined
                }
                aria-label={t('chat.messageLabel')}
                aria-describedby={suggestion.text === null ? undefined : suggestionHint}
                {...mention.fieldProps}
                onCompositionStart={() => {
                  mention.fieldProps.onCompositionStart();
                  suggestion.dismiss();
                }}
                onChange={(event) => {
                  setText(event.target.value);
                  suggestion.onTyped(event.target.value);
                  mention.track();
                }}
                onKeyDown={onKeyDown}
                onPaste={onPaste}
              />
              {suggestion.text !== null && (
                <SuggestionGhost
                  key={suggestion.text}
                  ref={suggestionLine}
                  text={suggestion.text}
                  hintId={suggestionHint}
                />
              )}
            </div>
            <VoiceMic draftKey={tabId} field={field} onPut={insertText} />
            <SendControls
              tabId={tabId}
              isWorking={isWorking}
              hasDraft={hasDraft}
              isHolding={sendHold.isHolding}
              waiting={waiting}
              isFull={isFull}
              canSend={canSend}
              onSend={() => void send()}
            />
            {isDropping && hasDraft && (
              <span className={styles.dropHint} aria-hidden="true">
                {t('chat.drop.hint')}
              </span>
            )}
          </div>
        </div>
      </div>
      <PromptFooter tabId={tabId} panel={panel} onPanelChange={setPanel} readDraft={readContents} />
    </div>
  );
}
