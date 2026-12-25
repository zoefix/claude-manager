import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ClaudeVersionChange, InstanceView } from '@/ipc/types';
import { type ClaudeVersionProblem, claudeVersionProblem } from '@/lib/claudeVersion';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import { type ClaudeVersionChoice, ClaudeVersionRows } from '../claudeVersion/ClaudeVersionRows';
import styles from '../claudeVersion/claudeVersion.module.css';
import {
  claudeVersionProblemText,
  claudeVersionServerProblem,
  useClaudeVersionPlaceholder,
} from '../claudeVersion/claudeVersionText';
import { useAskedForPart } from './providers/useAskedForPart';
import { useInstanceUpdate } from './useInstanceUpdate';

/**
 * Which Claude Code the account's Linux gets: the latest, updating itself, or one version held
 * in place. A change applies at the next start, so the group says when one is waiting.
 */
export function ClaudeVersionGroup({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const placeholder = useClaudeVersionPlaceholder();
  const part = useAskedForPart('claude', 'version');
  const saved = view.instance.claudeVersion ?? null;
  const [choice, setChoice] = useState<ClaudeVersionChoice>(saved ? 'pinned' : 'latest');
  const [text, setText] = useState(saved ?? '');
  const [problem, setProblem] = useState<ClaudeVersionProblem | null>(null);

  useEffect(() => {
    setChoice(saved ? 'pinned' : 'latest');
    setText(saved ?? '');
    setProblem(null);
  }, [saved]);

  const { state, claudeCode, setup } = view.status;
  const isActive = state.kind === 'starting' || state.kind === 'running';
  const waitsForStart =
    isActive && claudeCode !== undefined && saved !== (claudeCode.pinned ?? null);
  // This start could not install the version still chosen: say so on its field.
  const isUnavailable =
    setup?.kind === 'failed' &&
    setup.error.code === 'claude_version_unavailable' &&
    saved !== null &&
    setup.error.params?.version === saved &&
    text.trim() === saved;

  const serverProblem = claudeVersionServerProblem(update.error);
  const shownProblem = problem ?? serverProblem;
  const errorMessage = shownProblem
    ? claudeVersionProblemText(t, shownProblem)
    : isUnavailable
      ? t('accountForm.claudeVersion.errors.unavailable', { version: saved })
      : undefined;

  const apply = (change: ClaudeVersionChange) =>
    update.applyAsync({ claudeVersion: change }).then(
      () => true,
      () => false,
    );

  const choose = (next: ClaudeVersionChoice) => {
    setChoice(next);
    setProblem(null);
    update.clearError();
    if (next === 'pinned') return;
    setText(saved ?? '');
    if (saved === null) return;
    void apply({ kind: 'latest' }).then((isSaved) => {
      if (!isSaved) setChoice('pinned');
    });
  };

  const commit = () => {
    const value = text.trim();
    // As in the create sheet: an empty field asks for a version rather than staying silent.
    if (value === '') {
      setText('');
      setProblem({ kind: 'empty' });
      return;
    }
    if (value === (saved ?? '')) {
      setText(value);
      return;
    }
    // Enter, then leaving the field, sends it once.
    const pending = update.pendingPatch?.claudeVersion;
    if (pending?.kind === 'pin' && pending.value === value) return;
    const found = claudeVersionProblem(value);
    setProblem(found);
    if (found) return;
    setText(value);
    void apply({ kind: 'pin', value });
  };

  return (
    <SettingsPart
      ref={part}
      title={t('accountSettings.provider.version')}
      notice={
        update.error &&
        !serverProblem && <ErrorNotice error={update.error} instanceId={view.instance.id} />
      }
    >
      <ClaudeVersionRows
        label={t('accountSettings.claudeVersion.title')}
        choice={choice}
        onChoiceChange={choose}
        choiceDescription={waitsForStart ? t('accountSettings.claudeVersion.nextStart') : undefined}
        text={text}
        onTextChange={(next) => {
          setText(next);
          setProblem(null);
          update.clearError();
        }}
        onCommit={commit}
        onRevert={() => {
          setText(saved ?? '');
          setProblem(null);
          update.clearError();
        }}
        errorMessage={errorMessage}
        placeholder={placeholder}
      />
      {claudeCode?.version && (
        <SettingsRow label={t('accountSettings.claudeVersion.installed')}>
          <span className={styles.installed}>{claudeCode.version}</span>
        </SettingsRow>
      )}
    </SettingsPart>
  );
}
