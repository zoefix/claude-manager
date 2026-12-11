import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { VoiceLlm } from '@/ipc/types';
import { NumberField } from '@/ui/NumberField';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Slider } from '@/ui/Slider';
import styles from './VoiceSettings.module.css';
import { MAX_TOKENS, TEMPERATURE, TIMEOUT_SECS } from './validation';

const ONE_DECIMAL: Intl.NumberFormatOptions = {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
};

/** How freely the model writes, how much it may write, and how long to wait for it. */
export function LlmLimitsRows({
  llm,
  onChange,
}: {
  llm: VoiceLlm;
  onChange: (patch: Partial<VoiceLlm>) => void;
}) {
  const { t } = useTranslation();
  const tokensLabel = useId();
  const timeoutLabel = useId();
  const timeoutNote = useId();
  // The thumb follows the hand; the value is saved once it is let go.
  const [temperature, setTemperature] = useState(llm.temperature);
  useEffect(() => setTemperature(llm.temperature), [llm.temperature]);

  return (
    <>
      <SettingsRow label={t('settings.voice.llm.temperature')}>
        <Slider
          label={t('settings.voice.llm.temperature')}
          value={temperature}
          minValue={TEMPERATURE.min}
          maxValue={TEMPERATURE.max}
          step={0.1}
          formatOptions={ONE_DECIMAL}
          onChange={setTemperature}
          onChangeEnd={(value) => {
            // Tenths only, so 0.30000000000000004 never reaches the daemon.
            const rounded = Math.round(value * 10) / 10;
            if (rounded !== llm.temperature) onChange({ temperature: rounded });
          }}
          className={styles.slider}
        />
      </SettingsRow>
      <SettingsRow label={t('settings.voice.llm.maxTokens')} labelId={tokensLabel}>
        <NumberField
          aria-labelledby={tokensLabel}
          value={llm.maxTokens}
          minValue={MAX_TOKENS.min}
          maxValue={MAX_TOKENS.max}
          formatOptions={{ maximumFractionDigits: 0 }}
          onChange={(maxTokens) => {
            if (Number.isFinite(maxTokens) && maxTokens !== llm.maxTokens) {
              onChange({ maxTokens: Math.round(maxTokens) });
            }
          }}
          className={styles.narrow}
        />
      </SettingsRow>
      <SettingsRow
        label={t('settings.voice.llm.timeout')}
        labelId={timeoutLabel}
        description={t('settings.voice.llm.timeoutNote')}
        descriptionId={timeoutNote}
      >
        <NumberField
          aria-labelledby={timeoutLabel}
          aria-describedby={timeoutNote}
          value={llm.timeoutSecs}
          minValue={TIMEOUT_SECS.min}
          maxValue={TIMEOUT_SECS.max}
          formatOptions={{ style: 'unit', unit: 'second', unitDisplay: 'short' }}
          onChange={(timeoutSecs) => {
            if (Number.isFinite(timeoutSecs) && timeoutSecs !== llm.timeoutSecs) {
              onChange({ timeoutSecs: Math.round(timeoutSecs) });
            }
          }}
          className={styles.narrow}
        />
      </SettingsRow>
    </>
  );
}
