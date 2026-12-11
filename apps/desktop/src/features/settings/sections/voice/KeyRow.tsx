import { type ReactNode, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { VoicePart } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { SecureField } from '@/ui/SecureField';
import { SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot } from '@/ui/StatusDot';
import { useSetVoiceKey } from './useVoice';
import styles from './VoiceSettings.module.css';
import { keyProblem } from './validation';

export interface KeyRowProps {
  part: VoicePart;
  label: string;
  /** Whether a key is stored; undefined while that is being read. */
  hasKey: boolean | undefined;
  /** Where to get a key, under the label. */
  hint?: ReactNode;
}

/**
 * A service's key, which goes one way only: typed here, saved to the keychain by the daemon
 * (`voice.setKey`), and never read back. Once stored the row only says so, with a way to put
 * in another one or remove it.
 */
export function KeyRow({ part, label, hasKey, hint }: KeyRowProps) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const setKey = useSetVoiceKey();
  const labelId = useId();
  const stateId = useId();
  const [draft, setDraft] = useState('');
  const [isReplacing, setReplacing] = useState(false);
  const [isChecked, setChecked] = useState(false);
  const [isRemoving, setRemoving] = useState(false);
  const replaceButton = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const focusAfter = useRef<'replace' | 'field' | null>(null);

  const isEntering = hasKey === false || isReplacing;
  useEffect(() => {
    if (focusAfter.current === 'replace' && !isEntering) replaceButton.current?.focus();
    if (focusAfter.current === 'field' && isEntering) field.current?.focus();
    focusAfter.current = null;
  }, [isEntering]);

  const problem = isChecked ? keyProblem(draft) : null;
  const problemText = problem && t(`settings.voice.key.problems.${problem}`);

  const finishEntering = () => {
    setDraft('');
    setChecked(false);
    setReplacing(false);
  };
  const save = () => {
    setChecked(true);
    if (keyProblem(draft) !== null) return;
    setKey.mutate(
      { part, key: draft.trim() },
      {
        onSuccess: () => {
          focusAfter.current = 'replace';
          finishEntering();
          announce(t('settings.voice.key.saved', { name: label }));
        },
        onError: (error) => showError(error),
        // The typed key lives on in the mutation's variables until it is reset.
        onSettled: () => setKey.reset(),
      },
    );
  };
  const remove = (close: () => void) => {
    setKey.mutate(
      { part, key: null },
      {
        onSuccess: () => {
          close();
          focusAfter.current = 'field';
          finishEntering();
          announce(t('settings.voice.key.removed', { name: label }));
        },
        onError: (error) => {
          close();
          showError(error);
        },
        onSettled: () => setKey.reset(),
      },
    );
  };

  if (hasKey === undefined) {
    return (
      <SettingsRow label={label} aria-busy="true">
        <span className={styles.placeholder} />
      </SettingsRow>
    );
  }

  if (!isEntering) {
    return (
      <SettingsRow
        label={label}
        labelId={labelId}
        description={
          <span className={styles.lines}>
            <span id={stateId} className={styles.state} data-tone="ok">
              <StatusDot tone="ok" size="small" />
              {t('settings.voice.key.set')}
            </span>
            {hint}
          </span>
        }
      >
        <Button
          ref={replaceButton}
          size="small"
          aria-describedby={`${labelId} ${stateId}`}
          onPress={() => {
            focusAfter.current = 'field';
            setReplacing(true);
          }}
        >
          {t('settings.voice.key.replace')}
        </Button>
        <Button
          size="small"
          tone="danger"
          aria-describedby={labelId}
          onPress={() => setRemoving(true)}
        >
          {t('settings.voice.key.remove')}
        </Button>
        <AlertDialog
          isOpen={isRemoving}
          onOpenChange={setRemoving}
          tone="danger"
          title={t('settings.voice.key.removeTitle', { name: label })}
          actions={(close) => (
            <>
              <Button onPress={close} autoFocus>
                {t('common.cancel')}
              </Button>
              <Button
                variant="destructive"
                isPending={setKey.isPending}
                onPress={() => remove(close)}
              >
                {t('settings.voice.key.remove')}
              </Button>
            </>
          )}
        >
          <p>
            {t(
              isWindows()
                ? 'settings.voice.key.windows.removeBody'
                : 'settings.voice.key.removeBody',
            )}
          </p>
        </AlertDialog>
      </SettingsRow>
    );
  }

  return (
    <SettingsRow label={label} labelId={labelId} description={hint} className={styles.fieldRow}>
      <div className={styles.keyEntry}>
        <SecureField
          aria-labelledby={labelId}
          inputRef={field}
          value={draft}
          placeholder={t('settings.voice.key.placeholder')}
          isMono
          errorMessage={problemText}
          isInvalid={problem !== null}
          onChange={(text) => {
            setDraft(text);
            if (isChecked && keyProblem(text) === null) setChecked(false);
          }}
          onKeyDown={(event) => {
            if (isComposing(event)) return;
            if (event.key === 'Enter') save();
            else if (event.key === 'Escape' && isReplacing) {
              focusAfter.current = 'replace';
              finishEntering();
            } else event.continuePropagation();
          }}
          className={classNames(styles.keyField, styles.wordsPlaceholder)}
        />
        <div className={styles.keyActions}>
          {isReplacing && (
            <Button
              size="small"
              onPress={() => {
                focusAfter.current = 'replace';
                finishEntering();
              }}
            >
              {t('common.cancel')}
            </Button>
          )}
          <Button
            size="small"
            variant="primary"
            isDisabled={draft.trim() === ''}
            isPending={setKey.isPending}
            onPress={save}
          >
            {t('settings.voice.key.save')}
          </Button>
        </div>
      </div>
    </SettingsRow>
  );
}
