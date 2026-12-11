import { RefreshCw } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import type { VoiceLlm } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot } from '@/ui/StatusDot';
import { CommitField } from './CommitField';
import { ModelCombo } from './ModelCombo';
import styles from './ModelRow.module.css';
import { presetFor, protocolDefault } from './presets';
import { useVoiceModels } from './useVoiceModels';
import shared from './VoiceSettings.module.css';
import { MAX_MODEL, modelProblem } from './validation';

export interface ModelRowProps {
  llm: VoiceLlm;
  /** Whether the language model key is saved; undefined while that is read. */
  hasKey: boolean | undefined;
  onChange: (model: string) => void;
}

/**
 * 「模型」: chosen from the models the service lists with the saved key, refreshed by hand or
 * when the protocol, address or key changes. A service that lists none gets a text field.
 */
export function ModelRow({ llm, hasKey, onChange }: ModelRowProps) {
  const { t } = useTranslation();
  const labelId = useId();
  const noteId = useId();
  const models = useVoiceModels(llm.protocol, llm.baseUrl, hasKey);
  const error = models.error ? toApiError(models.error) : null;
  const isManual = error?.code === 'voice_models_unsupported';
  const isLoading = models.isFetching || models.isSettling;
  const list = models.data?.models;

  const note =
    hasKey === false ? (
      <span className={shared.state}>{t('settings.voice.test.needsKey')}</span>
    ) : isManual ? (
      <span className={styles.note}>{t('settings.voice.models.manualNote')}</span>
    ) : error && !isLoading ? (
      <span className={styles.problem}>
        <span className={shared.state} data-tone="danger">
          <StatusDot tone="danger" size="small" />
          <span>
            {t('settings.voice.models.failed', {
              reason: describeError(error, currentLanguage()).title,
            })}
          </span>
        </span>
        <Button
          variant="plain"
          size="small"
          className={styles.retry}
          onPress={() => void models.refetch()}
        >
          {t('common.retry')}
        </Button>
      </span>
    ) : isLoading && !list ? (
      <span className={shared.state}>{t('settings.voice.models.loading')}</span>
    ) : list?.length === 0 ? (
      <span className={shared.state}>{t('settings.voice.models.empty')}</span>
    ) : null;

  const example =
    presetFor(llm.baseUrl)?.model ?? (llm.baseUrl ? null : protocolDefault(llm.protocol).model);
  return (
    <SettingsRow
      label={t('settings.voice.llm.model')}
      labelId={labelId}
      description={
        note && (
          <span id={noteId} role="status">
            {note}
          </span>
        )
      }
      className={shared.fieldRow}
    >
      <div className={styles.control}>
        {isManual ? (
          <CommitField
            aria-labelledby={labelId}
            aria-describedby={noteId}
            value={llm.model}
            placeholder={
              example
                ? t('settings.voice.llm.modelExample', { model: example })
                : t('settings.voice.llm.modelPlaceholder')
            }
            isMono
            hasWordsPlaceholder
            maxLength={MAX_MODEL}
            problem={(text) => {
              const found = modelProblem(text.trim());
              return found && t(`settings.voice.problems.${found}`, { max: MAX_MODEL });
            }}
            onCommit={(text) => onChange(text.trim())}
          />
        ) : (
          <ModelCombo
            aria-labelledby={labelId}
            aria-describedby={note ? noteId : undefined}
            models={list ?? []}
            value={llm.model}
            onChange={onChange}
            isDisabled={hasKey !== true || (!list && !error)}
          />
        )}
        <IconButton
          size="small"
          label={t('settings.voice.models.refresh')}
          icon={<RefreshCw />}
          isPending={hasKey === true && isLoading}
          isDisabled={hasKey !== true}
          onPress={() => void models.refetch()}
          className={styles.refresh}
        />
      </div>
    </SettingsRow>
  );
}
