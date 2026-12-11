import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsRow } from '@/ui/SettingsGroup';
import styles from './VoiceSettings.module.css';

/** cm-model's `VOICE_ASR_RESOURCE_IDS`, the first the default, by their names in the console. */
export const ASR_RESOURCES = [
  ['volc.seedasr.sauc.duration', 'seedDuration'],
  ['volc.seedasr.sauc.concurrent', 'seedConcurrent'],
  ['volc.bigasr.sauc.duration', 'bigDuration'],
  ['volc.bigasr.sauc.concurrent', 'bigConcurrent'],
] as const;

export interface ResourceSelectProps {
  value: string;
  onChange: (resourceId: string) => void;
}

/**
 * 「資源 ID」: which of Volcengine's recognition resources the key pays for. One saved some other
 * way stays as it is, offered as 「自訂」 so choosing nothing loses nothing.
 */
export function ResourceSelect({ value, onChange }: ResourceSelectProps) {
  const { t } = useTranslation();
  const labelId = useId();
  const isKnown = ASR_RESOURCES.some(([id]) => id === value);
  return (
    <SettingsRow label={t('settings.voice.asr.resourceId')} labelId={labelId}>
      <Select<string>
        aria-labelledby={labelId}
        value={value}
        onChange={(next) => {
          if (next !== value) onChange(next);
        }}
        width="auto"
        className={styles.resource}
      >
        {ASR_RESOURCES.map(([id, name]) => {
          const label = t(`settings.voice.asr.resources.${name}`);
          return (
            <SelectItem
              key={id}
              id={id}
              textValue={label}
              // Under the name, not beside it: the names are long enough already.
              description={<span className={styles.mono}>{id}</span>}
            >
              {label}
            </SelectItem>
          );
        })}
        {!isKnown && value !== '' && (
          <SelectItem
            id={value}
            textValue={t('settings.voice.asr.resources.custom', { id: value })}
          >
            {t('settings.voice.asr.resources.custom', { id: value })}
          </SelectItem>
        )}
      </Select>
    </SettingsRow>
  );
}
