import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { VoiceAsr, VoicePreferences } from '@/ipc/types';
import { Disclosure } from '@/ui/Disclosure';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { CommitField } from './CommitField';
import { ConsoleHint } from './ConsoleHint';
import { GlossaryRow } from './GlossaryRow';
import { KeyRow } from './KeyRow';
import { ResourceSelect } from './ResourceSelect';
import { TestRow } from './TestRow';
import type { VoiceChoices } from './useVoice';
import styles from './VoiceSettings.module.css';
import { MAX_URL, serviceUrlProblem } from './validation';

/** cm-model's `VOICE_ASR_ENDPOINT`. */
export const ASR_ENDPOINT = 'wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async';

export interface AsrGroupProps {
  voice: VoicePreferences;
  choices: VoiceChoices;
  hasKey: boolean | undefined;
}

/**
 * Volcengine's streaming recognition, with the new console's API key alone: the key, which
 * recognition resource it pays for, its address and the hot words.
 */
export function AsrGroup({ voice, choices, hasKey }: AsrGroupProps) {
  const { t } = useTranslation();
  const endpointLabel = useId();
  const { asr } = voice;
  const changeAsr = (patch: Partial<VoiceAsr>) =>
    choices.change((current) => ({ ...current, asr: { ...current.asr, ...patch } }));

  return (
    <div className={styles.section}>
      <SettingsGroup title={t('settings.voice.asr.title')}>
        <KeyRow
          part="asr"
          label={t('settings.voice.asr.apiKey')}
          hasKey={hasKey}
          hint={<ConsoleHint />}
        />
        <ResourceSelect
          value={asr.resourceId}
          onChange={(resourceId) => changeAsr({ resourceId })}
        />
        <TestRow
          part="asr"
          notReady={hasKey === false ? t('settings.voice.test.needsKey') : null}
          inputs={JSON.stringify([asr, hasKey, voice.proxy])}
          whenSaved={choices.whenSaved}
        />
      </SettingsGroup>
      <Disclosure title={t('settings.voice.advanced')} className={styles.advanced}>
        <SettingsGroup className={styles.advancedGroup}>
          <SettingsRow
            label={t('settings.voice.asr.endpoint')}
            labelId={endpointLabel}
            className={styles.fieldRow}
          >
            <CommitField
              aria-labelledby={endpointLabel}
              value={asr.endpoint === ASR_ENDPOINT ? '' : asr.endpoint}
              placeholder={ASR_ENDPOINT}
              isMono
              maxLength={MAX_URL}
              problem={(text) => {
                const found = serviceUrlProblem(text.trim(), 'wss', 'ws');
                return found && t(`settings.voice.problems.${found}Ws`);
              }}
              onCommit={(text) => changeAsr({ endpoint: text.trim() || ASR_ENDPOINT })}
            />
          </SettingsRow>
        </SettingsGroup>
      </Disclosure>
      <GlossaryRow voice={voice} choices={choices} />
    </div>
  );
}
