import { FileWarning, SquareTerminal } from 'lucide-react';
import { type ReactNode, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { checkingProxyText, isBusy } from '@/features/accounts/accountStatus';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import type { InstanceView, Provider } from '@/ipc/types';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { InfoTip } from '@/ui/InfoTip';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import { Spinner } from '@/ui/Spinner';
import { type EditorStatus, InstructionsEditor } from './InstructionsEditor';
import { INSTRUCTION_FILES } from './instructionFiles';
import styles from './personalization.module.css';
import { useInstructions } from './useInstructions';

const SAVED_NOTE_MS = 2500;

/** How `of` works in the account: `~/.claude/CLAUDE.md` or `~/.codex/AGENTS.md` in its Linux. */
export function InstructionsGroup({
  view,
  of,
  isInTab = false,
}: {
  view: InstanceView;
  of: Provider;
  /** Under its tab, in a card with those of the other agents. */
  isInTab?: boolean;
}) {
  const { t } = useTranslation();
  const { id } = view.instance;
  const { state } = view.status;
  const isRunning = state.kind === 'running';
  const actions = useAccountActions(view);
  const instructions = useInstructions(id, of, isRunning);
  const { note } = INSTRUCTION_FILES[of];
  const { file, save, isDirty, isOutdated } = instructions;
  const justSaved = useJustSaved(save.data, isDirty);

  const saveError = save.error ? toApiError(save.error) : null;
  const startButton = (
    <Button size="small" onPress={actions.startSandbox} isDisabled={!actions.canStart}>
      {t('accountSettings.personalization.start')}
    </Button>
  );

  let content: ReactNode;
  if (!isRunning && !isDirty) {
    content = (
      <LinuxNotRunning
        view={view}
        of={of}
        onStart={actions.startSandbox}
        cantStart={actions.cantStart}
      />
    );
  } else if (instructions.path === undefined) {
    const failure = file.isError ? describeError(toApiError(file.error), currentLanguage()) : null;
    content = failure ? (
      <div className={styles.placeholder} role="alert">
        <EmptyState
          headingLevel={3}
          icon={<FileWarning />}
          title={failure.title}
          description={failure.hint}
          actions={
            <Button size="small" onPress={() => void file.refetch()}>
              {t('common.retry')}
            </Button>
          }
        />
      </div>
    ) : (
      <div className={styles.placeholder}>
        <EmptyState
          headingLevel={3}
          icon={<Spinner />}
          title={t('accountSettings.personalization.loading')}
        />
      </div>
    );
  } else {
    const status: EditorStatus = save.isPending
      ? 'saving'
      : isDirty
        ? 'unsaved'
        : justSaved
          ? 'saved'
          : instructions.exists
            ? null
            : 'new';
    content = (
      <InstructionsEditor
        label={t(`accountSettings.personalization.${of}.editorLabel`)}
        path={instructions.path}
        text={instructions.text}
        bytes={instructions.bytes}
        maxBytes={instructions.maxBytes}
        status={status}
        isDirty={isDirty}
        isSaving={save.isPending}
        canSave={isRunning && isDirty && !isOutdated && instructions.bytes <= instructions.maxBytes}
        onChange={(text) => {
          save.reset();
          instructions.edit(text);
        }}
        onSave={instructions.submit}
        onDiscard={() => {
          save.reset();
          instructions.discard();
        }}
      />
    );
  }

  const notices = [
    !isRunning && isDirty && (
      <Banner key="kept" tone="warn" actions={startButton}>
        {t('accountSettings.personalization.draftKept')}
      </Banner>
    ),
    isRunning && isOutdated && (
      <Banner
        key="outdated"
        tone="warn"
        actions={
          <>
            <Button size="small" onPress={instructions.reload}>
              {t('accountSettings.personalization.reload')}
            </Button>
            <Button size="small" onPress={instructions.keepMine}>
              {t('accountSettings.personalization.keepMine')}
            </Button>
          </>
        }
      >
        {t(`accountSettings.personalization.${of}.changedOutside`)}
      </Banner>
    ),
    saveError && saveError.code !== 'instructions_changed' && (
      <ErrorNotice key="save" error={saveError} instanceId={id} retry={instructions.submit} />
    ),
    file.isError && instructions.path !== undefined && isRunning && (
      <ErrorNotice
        key="read"
        error={toApiError(file.error)}
        instanceId={id}
        retry={() => void file.refetch()}
      />
    ),
  ].filter(Boolean);
  const description = t(`accountSettings.personalization.${of}.description`);
  const footer = note && t(note);
  if (isInTab) {
    return (
      <SettingsPart
        title={t('accountSettings.personalization.title')}
        info={
          <InfoTip label={t('accountSettings.personalization.aboutLabel')}>
            <p>{description}</p>
          </InfoTip>
        }
        footer={footer}
        notice={notices.length > 0 && <div className={styles.notice}>{notices}</div>}
      >
        <div className={styles.inTab}>{content}</div>
      </SettingsPart>
    );
  }
  return (
    <>
      <SettingsGroup
        title={t(`accountSettings.personalization.${of}.title`)}
        description={description}
        footer={footer}
      >
        {content}
      </SettingsGroup>
      {notices}
    </>
  );
}

function LinuxNotRunning({
  view,
  of,
  cantStart,
  onStart,
}: {
  view: InstanceView;
  of: Provider;
  /** Why the account can't start, under the disabled button. */
  cantStart: string | undefined;
  onStart: () => void;
}) {
  const { t } = useTranslation();
  const { state } = view.status;
  if (state.kind === 'starting' || isBusy(state)) {
    const isStarting = state.kind === 'starting';
    return (
      <div className={styles.placeholder}>
        <EmptyState
          headingLevel={3}
          icon={<Spinner />}
          title={t(
            isStarting
              ? 'accountSettings.personalization.starting'
              : state.kind === 'moving'
                ? 'status.moving'
                : 'accountSettings.personalization.stopping',
          )}
          description={
            isStarting
              ? state.phase === 'checkingProxy'
                ? checkingProxyText(view, { t, proxy: undefined })
                : t(`phaseDetail.${state.phase}`)
              : undefined
          }
          footnote={isStarting ? t('accountSettings.personalization.loadsWhenReady') : undefined}
        />
      </div>
    );
  }
  return (
    <div className={styles.placeholder}>
      <EmptyState
        headingLevel={3}
        icon={<SquareTerminal />}
        title={t('accountSettings.personalization.stoppedTitle')}
        description={t(`accountSettings.personalization.${of}.stoppedDescription`)}
        actions={
          <Button variant="primary" onPress={onStart} isDisabled={cantStart !== undefined}>
            {t('accountSettings.personalization.start')}
          </Button>
        }
        footnote={cantStart}
      />
    </div>
  );
}

/** True for a moment after each save, until the text changes again. */
function useJustSaved(saved: unknown, isDirty: boolean): boolean {
  const [isShown, setShown] = useState(false);
  useEffect(() => {
    if (!saved) return;
    setShown(true);
    const timer = setTimeout(() => setShown(false), SAVED_NOTE_MS);
    return () => clearTimeout(timer);
  }, [saved]);
  return isShown && !isDirty;
}
