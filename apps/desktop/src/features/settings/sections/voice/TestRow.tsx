import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import type { VoicePart } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot } from '@/ui/StatusDot';
import { useSeconds } from './useSeconds';
import styles from './VoiceSettings.module.css';

type Outcome =
  | { kind: 'ok'; latencyMs: number; sample: string }
  | { kind: 'failed'; title: string; hint: string };

export interface TestRowProps {
  part: VoicePart;
  /** Why it can't be tried yet, such as no key; null once it can. */
  notReady: string | null;
  /** The settings the test depends on; a change makes the last result stale, so it goes. */
  inputs: string;
  /** Settles once the latest changes are saved, so the test uses them. */
  whenSaved: () => Promise<unknown>;
}

/** The daemon words a failed test as the catalog's title, a line break, then its hint. */
function failedFrom(message: string): Outcome {
  const [title = '', ...hint] = message.split('\n');
  return { kind: 'failed', title, hint: hint.join(' ').trim() };
}

/** 「測試連線」 for one service, with what came of it under the label. */
export function TestRow({ part, notReady, inputs, whenSaved }: TestRowProps) {
  const { t } = useTranslation();
  const seconds = useSeconds();
  const labelId = useId();
  const resultId = useId();
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const test = useDaemonMutation('voice.test');

  const latestInputs = useRef(inputs);
  latestInputs.current = inputs;

  // biome-ignore lint/correctness/useExhaustiveDependencies: a change to the inputs clears it.
  useEffect(() => setOutcome(null), [inputs]);

  const run = async () => {
    setOutcome(null);
    const tested = inputs;
    // A result for settings changed while the test ran would describe what is no longer set.
    const show = (next: Outcome) => {
      if (latestInputs.current === tested) setOutcome(next);
    };
    await whenSaved();
    try {
      const result = await test.mutateAsync({ part });
      show(
        result.ok
          ? {
              kind: 'ok',
              latencyMs: result.latencyMs,
              sample: part === 'llm' ? result.message : '',
            }
          : failedFrom(result.message),
      );
    } catch (error) {
      show({ kind: 'failed', ...describeError(toApiError(error), currentLanguage()) });
    }
  };

  const description = test.isPending ? (
    <span className={styles.state}>{t('settings.voice.test.running')}</span>
  ) : outcome?.kind === 'ok' ? (
    <span className={styles.result}>
      <span className={styles.state} data-tone="ok">
        <StatusDot tone="ok" size="small" />
        {t('settings.voice.test.ok', { time: seconds(outcome.latencyMs) })}
      </span>
      {outcome.sample && <span className={styles.sample}>{outcome.sample}</span>}
    </span>
  ) : outcome?.kind === 'failed' ? (
    <span className={styles.result}>
      <span className={styles.state} data-tone="danger">
        <StatusDot tone="danger" size="small" />
        <span>{outcome.title}</span>
      </span>
      {outcome.hint && <span className={styles.sample}>{outcome.hint}</span>}
    </span>
  ) : (
    <span className={styles.state}>{notReady ?? t('settings.voice.test.never')}</span>
  );

  return (
    <SettingsRow
      label={t('settings.voice.test.label')}
      labelId={labelId}
      description={
        <span id={resultId} role="status">
          {description}
        </span>
      }
    >
      <Button
        size="small"
        aria-describedby={`${labelId} ${resultId}`}
        isDisabled={notReady !== null}
        isPending={test.isPending}
        onPress={() => void run()}
      >
        {outcome ? t('settings.voice.test.again') : t('settings.voice.test.run')}
      </Button>
    </SettingsRow>
  );
}
