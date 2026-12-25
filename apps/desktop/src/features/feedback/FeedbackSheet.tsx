import type { TFunction } from 'i18next';
import { Bug, Lightbulb, Send, Trash } from 'lucide-react';
import { type ReactNode, useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { useHost } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import type { FeedbackKind, InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Disclosure } from '@/ui/Disclosure';
import { InlineError } from '@/ui/InlineError';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Select, SelectItem } from '@/ui/Select';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { TextArea } from '@/ui/TextArea';
import { TextField } from '@/ui/TextField';
import { AttachmentList } from './AttachmentList';
import { chosenNames, defaultSelection, selectedBytes } from './attachments';
import styles from './FeedbackSheet.module.css';
import { isImageFile } from './images';
import { ScreenshotTray } from './ScreenshotTray';
import { Failed, Sending, Sent } from './SendStatus';
import { useFeedbackDraft } from './useFeedbackDraft';
import { useFeedbackSend } from './useFeedbackSend';

const NO_ACCOUNT = 'none';
/** Counters appear once the text gets this close to its limit. */
const COUNTER_FROM = 0.8;

/** 「回饋問題或建議」: a bug report or a suggestion, with the diagnostics the person picks. */
export function FeedbackSheet({ isOpen, onOpenChange }: ModalProps) {
  const { t } = useTranslation();
  const host = useHost();
  const format = useFormat();
  const { data: instances = [] } = useInstances();
  const draft = useFeedbackDraft();
  const sending = useFeedbackSend(draft.draftId, draft.markSent);
  const [kind, setKind] = useState<FeedbackKind>('bug');
  const [summary, setSummary] = useState('');
  const [details, setDetails] = useState('');
  const [instance, setInstance] = useState<InstanceId | null>(null);
  const [selection, setSelection] = useState<ReadonlySet<string>>(new Set());
  const [isTouched, setTouched] = useState(false);
  const [includeDumps, setIncludeDumps] = useState(false);
  const [isOptionalOpen, setOptionalOpen] = useState(false);
  const [isDropTarget, setDropTarget] = useState(false);
  const [showSummaryError, setShowSummaryError] = useState(false);
  const [isConfirmingDiscard, setConfirmingDiscard] = useState(false);

  const ready = draft.state.status === 'ready' ? draft.state.draft : null;
  const items = ready?.items ?? [];
  const limits = ready?.limits;
  const status = sending.state.status;

  // Until the person picks files themselves, the choice follows the kind and the account.
  useEffect(() => {
    if (!ready || isTouched) return;
    setSelection(defaultSelection(ready.items, kind, instance));
  }, [ready, kind, instance, isTouched]);

  const addFiles = useCallback(
    (files: readonly { name: string; blob?: Blob; path?: string | null }[]) => {
      const room = (limits?.maxImages ?? 6) - draft.screenshots.length;
      for (const file of files.slice(0, Math.max(0, room))) {
        if (file.blob) void draft.addScreenshot({ name: file.name, blob: file.blob });
        else if (file.path) void draft.addScreenshot({ name: file.name, path: file.path });
      }
    },
    [draft.addScreenshot, draft.screenshots.length, limits?.maxImages],
  );

  // Screenshots dropped on the window or pasted, only while the form is being written.
  const isEditing = isOpen && status === 'editing';
  useEffect(() => {
    if (!isEditing) return;
    return host.onFileDrop((event) => {
      if (event.phase === 'over') return;
      if (event.phase !== 'drop') {
        setDropTarget(event.phase === 'enter');
        return;
      }
      setDropTarget(false);
      addFiles(
        event.files
          .filter((file) => isImageFile({ name: file.name, type: file.file?.type ?? '' }))
          .map((file) => ({ name: file.name, blob: file.file ?? undefined, path: file.path })),
      );
    });
  }, [host, isEditing, addFiles]);
  useEffect(() => {
    if (!isEditing) return;
    const onPaste = (event: ClipboardEvent) => {
      const pictures = [...(event.clipboardData?.files ?? [])].filter((file) =>
        file.type.startsWith('image/'),
      );
      if (pictures.length === 0) return;
      event.preventDefault();
      addFiles(
        pictures.map((file) => ({
          name: file.name || t('feedback.screenshots.pasted'),
          blob: file,
        })),
      );
    };
    document.addEventListener('paste', onPaste);
    return () => document.removeEventListener('paste', onPaste);
  }, [isEditing, addFiles, t]);

  const toggle = (names: readonly string[], isSelected: boolean) => {
    setTouched(true);
    setSelection((current) => {
      const next = new Set(current);
      for (const name of names) {
        if (isSelected) next.add(name);
        else next.delete(name);
      }
      return next;
    });
  };

  const changeDumps = (include: boolean) => {
    setIncludeDumps(include);
    const dumps = items.filter((item) => item.kind === 'crashDump').map((item) => item.name);
    toggle(dumps, include);
  };

  const attached = useMemo(
    () => chosenNames(items, selection, includeDumps),
    [items, selection, includeDumps],
  );
  const attachedBytes = selectedBytes(items, new Set(attached));
  const images = draft.screenshots.flatMap((shot) =>
    shot.status === 'added' ? [shot.image.id] : [],
  );
  const isAddingImages = draft.screenshots.some((shot) => shot.status === 'adding');
  const isDirty = summary.trim() !== '' || details.trim() !== '' || draft.screenshots.length > 0;
  const titleText = summary.trim();

  const submit = () => {
    if (!ready) return;
    if (!titleText) {
      setShowSummaryError(true);
      return;
    }
    void sending.send({
      draft: ready.id,
      kind,
      title: titleText,
      description: details,
      instance: instance ?? undefined,
      items: attached,
      images,
      includeCrashDumps: includeDumps,
    });
  };

  const close = () => {
    draft.discard();
    onOpenChange(false);
  };
  const requestClose = (open: boolean) => {
    if (open) return;
    if (status !== 'sent' && (isDirty || status === 'sending')) {
      setConfirmingDiscard(true);
      return;
    }
    close();
  };

  const accountOptions = [...instances].sort(
    (left, right) => left.instance.slot - right.instance.slot,
  );

  return (
    <>
      <Sheet
        isOpen={isOpen}
        onOpenChange={requestClose}
        size="large"
        isDismissable={!isDirty && status !== 'sending'}
        title={t('feedback.title')}
        description={
          status === 'editing'
            ? t(kind === 'bug' ? 'feedback.descriptionBug' : 'feedback.descriptionSuggestion')
            : undefined
        }
        footer={() => (
          <Footer
            status={status}
            canSend={ready !== null && !isAddingImages}
            onCancel={() => requestClose(false)}
            onSend={submit}
            onEdit={sending.edit}
            onDone={close}
          />
        )}
      >
        {sending.state.status === 'sending' && (
          <Sending
            phase={sending.state.phase}
            sent={sending.state.sent}
            total={sending.state.total}
          />
        )}
        {sending.state.status === 'sent' && <Sent receipt={sending.state.receipt} kind={kind} />}
        {sending.state.status === 'failed' && <Failed error={sending.state.error} />}
        {status === 'editing' && (
          <form
            className={styles.form}
            onSubmit={(event) => {
              event.preventDefault();
              submit();
            }}
          >
            <SegmentedControl<FeedbackKind>
              className={styles.kind}
              aria-label={t('feedback.kind.label')}
              value={kind}
              onChange={setKind}
              segments={[
                { id: 'bug', label: t('feedback.kind.bug'), icon: <Bug aria-hidden="true" /> },
                {
                  id: 'suggestion',
                  label: t('feedback.kind.suggestion'),
                  icon: <Lightbulb aria-hidden="true" />,
                },
              ]}
            />
            <TextField
              label={t('feedback.summaryLabel')}
              value={summary}
              onChange={(value) => {
                setSummary(value);
                if (value.trim()) setShowSummaryError(false);
              }}
              placeholder={t(
                kind === 'bug'
                  ? 'feedback.summaryPlaceholderBug'
                  : 'feedback.summaryPlaceholderSuggestion',
              )}
              maxLength={limits?.maxTitleChars ?? 120}
              isRequired
              autoFocus
              errorMessage={showSummaryError ? t('feedback.summaryRequired') : undefined}
              description={counter(summary, limits?.maxTitleChars ?? 120, t)}
            />
            <TextArea
              label={t('feedback.detailsLabel')}
              value={details}
              onChange={setDetails}
              rows={6}
              placeholder={t(
                kind === 'bug'
                  ? 'feedback.detailsPlaceholderBug'
                  : 'feedback.detailsPlaceholderSuggestion',
              )}
              maxLength={limits?.maxDescriptionChars ?? 20_000}
              description={counter(details, limits?.maxDescriptionChars ?? 20_000, t)}
            />
            {accountOptions.length > 0 && (
              <Select<string>
                className={styles.account}
                width="fill"
                label={t('feedback.account.label')}
                value={instance ?? NO_ACCOUNT}
                onChange={(value) =>
                  setInstance(value === NO_ACCOUNT ? null : (value as InstanceId))
                }
              >
                <SelectItem id={NO_ACCOUNT}>{t('feedback.account.none')}</SelectItem>
                {accountOptions.map((view) => (
                  <SelectItem
                    key={view.instance.id}
                    id={view.instance.id}
                    textValue={view.instance.name}
                    detail={commandOf(view)}
                  >
                    {view.instance.name}
                  </SelectItem>
                ))}
              </Select>
            )}
            <ScreenshotTray
              screenshots={draft.screenshots}
              limit={limits?.maxImages ?? 6}
              isDropTarget={isDropTarget}
              onPick={(files) => addFiles(files.map((file) => ({ name: file.name, blob: file })))}
              onRemove={draft.removeScreenshot}
            />
            {kind === 'bug' ? (
              <section className={styles.attachments} aria-labelledby="feedback-attachments">
                <div className={styles.attachmentsHeader}>
                  <h3 id="feedback-attachments" className={styles.sectionTitle}>
                    {t('feedback.attachments.title')}
                  </h3>
                  {ready && (
                    <span className={styles.total}>
                      {attached.length > 0
                        ? t('feedback.attachments.summary', {
                            count: attached.length,
                            size: format.bytes(attachedBytes),
                          })
                        : t('feedback.attachments.nothing')}
                    </span>
                  )}
                </div>
                <Attachments
                  draftState={draft.state}
                  onRetry={() => void draft.retry()}
                  render={(folder) => (
                    <AttachmentList
                      items={items}
                      folder={folder}
                      selection={selection}
                      onToggle={toggle}
                      includeDumps={includeDumps}
                      onIncludeDumpsChange={changeDumps}
                      instances={instances}
                    />
                  )}
                />
              </section>
            ) : (
              <Disclosure
                className={styles.optional}
                isExpanded={isOptionalOpen || attached.length > 0}
                onExpandedChange={setOptionalOpen}
                title={
                  <span className={styles.optionalTitle}>
                    {t('feedback.attachments.optionalTitle')}
                    <span className={styles.tag}>
                      {attached.length > 0
                        ? t('feedback.attachments.summary', {
                            count: attached.length,
                            size: format.bytes(attachedBytes),
                          })
                        : t('feedback.attachments.optional')}
                    </span>
                  </span>
                }
              >
                <Attachments
                  draftState={draft.state}
                  onRetry={() => void draft.retry()}
                  render={(folder) => (
                    <AttachmentList
                      items={items}
                      folder={folder}
                      selection={selection}
                      onToggle={toggle}
                      includeDumps={includeDumps}
                      onIncludeDumpsChange={changeDumps}
                      instances={instances}
                    />
                  )}
                />
              </Disclosure>
            )}
          </form>
        )}
      </Sheet>
      <AlertDialog
        isOpen={isConfirmingDiscard}
        onOpenChange={setConfirmingDiscard}
        icon={<Trash />}
        title={t('feedback.discard.title')}
        actions={(dismiss) => (
          <>
            <Button onPress={dismiss} autoFocus>
              {t('feedback.discard.keep')}
            </Button>
            <Button
              variant="destructive"
              onPress={() => {
                dismiss();
                close();
              }}
            >
              {t('feedback.discard.confirm')}
            </Button>
          </>
        )}
      >
        <p>{t('feedback.discard.body')}</p>
      </AlertDialog>
    </>
  );
}

function counter(text: string, limit: number, t: TFunction): string | undefined {
  const count = [...text].length;
  return count >= limit * COUNTER_FROM ? t('feedback.characters', { count, limit }) : undefined;
}

function Attachments({
  draftState,
  onRetry,
  render,
}: {
  draftState: ReturnType<typeof useFeedbackDraft>['state'];
  onRetry: () => void;
  render: (folder: string) => ReactNode;
}) {
  const { t } = useTranslation();
  if (draftState.status === 'ready') return <>{render(draftState.draft.folder)}</>;
  if (draftState.status === 'failed') {
    return (
      <InlineError
        tone="warn"
        title={t('feedback.attachments.prepareFailed')}
        details={{ code: draftState.error.code, message: draftState.error.message }}
        actions={
          <Button size="small" onPress={onRetry}>
            {t('feedback.attachments.retry')}
          </Button>
        }
      />
    );
  }
  return (
    <div className={styles.preparing} role="status">
      <div className={styles.preparingLabel}>
        <Spinner size="small" />
        <span>{t('feedback.attachments.preparing')}</span>
      </div>
      {[72, 54, 64, 46].map((width) => (
        <span key={width} className={styles.placeholder} style={{ width: `${width}%` }} />
      ))}
    </div>
  );
}

function Footer({
  status,
  canSend,
  onCancel,
  onSend,
  onEdit,
  onDone,
}: {
  status: ReturnType<typeof useFeedbackSend>['state']['status'];
  canSend: boolean;
  onCancel: () => void;
  onSend: () => void;
  onEdit: () => void;
  onDone: () => void;
}) {
  const { t } = useTranslation();
  switch (status) {
    case 'editing':
      return (
        <>
          <Button onPress={onCancel}>{t('common.cancel')}</Button>
          <Button variant="primary" icon={<Send />} isDisabled={!canSend} onPress={onSend}>
            {t('feedback.send')}
          </Button>
        </>
      );
    case 'sending':
      return <Button onPress={onCancel}>{t('common.cancel')}</Button>;
    case 'sent':
      return (
        <Button variant="primary" onPress={onDone} autoFocus>
          {t('common.done')}
        </Button>
      );
    case 'failed':
      return (
        <>
          <Button onPress={onEdit}>{t('feedback.failed.edit')}</Button>
          <Button variant="primary" onPress={onSend}>
            {t('feedback.failed.retry')}
          </Button>
        </>
      );
  }
}
