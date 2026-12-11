import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { VoiceLlm, VoiceLlmProtocol, VoicePreferences } from '@/ipc/types';
import { Disclosure } from '@/ui/Disclosure';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { CommitField } from './CommitField';
import { KeyRow } from './KeyRow';
import { LlmLimitsRows } from './LlmLimitsRows';
import { ModelRow } from './ModelRow';
import { PresetMenu, presetFor, protocolDefault } from './presets';
import { TestRow } from './TestRow';
import type { VoiceChoices } from './useVoice';
import styles from './VoiceSettings.module.css';
import { MAX_URL, serviceUrlProblem } from './validation';

export interface LlmGroupProps {
  voice: VoicePreferences;
  choices: VoiceChoices;
  hasKey: boolean | undefined;
}

/** The language model that polishes: how it is asked, where, with which key and model. */
export function LlmGroup({ voice, choices, hasKey }: LlmGroupProps) {
  const { t } = useTranslation();
  const protocolLabel = useId();
  const urlLabel = useId();
  const { llm } = voice;
  const changeLlm = (patch: Partial<VoiceLlm>) =>
    choices.change((current) => ({ ...current, llm: { ...current.llm, ...patch } }));

  const switchProtocol = (protocol: VoiceLlmProtocol) => {
    if (protocol === llm.protocol) return;
    // A preset address of the other protocol would be wrong for this one: back to its own.
    const preset = presetFor(llm.baseUrl);
    const baseUrl = preset && preset.protocol !== protocol ? '' : llm.baseUrl;
    changeLlm({ protocol, baseUrl });
  };

  const notReady =
    hasKey === false
      ? t('settings.voice.test.needsKey')
      : llm.model === ''
        ? t('settings.voice.test.needsModel')
        : null;

  return (
    <div className={styles.section}>
      <SettingsGroup title={t('settings.voice.llm.title')}>
        <SettingsRow label={t('settings.voice.llm.protocol')} labelId={protocolLabel}>
          <SegmentedControl<VoiceLlmProtocol>
            aria-labelledby={protocolLabel}
            value={llm.protocol}
            onChange={switchProtocol}
            segments={[
              { id: 'openai', label: t('settings.voice.llm.openai') },
              { id: 'anthropic', label: t('settings.voice.llm.anthropic') },
            ]}
          />
        </SettingsRow>
        <SettingsRow
          label={t('settings.voice.llm.baseUrl')}
          labelId={urlLabel}
          className={styles.fieldRow}
        >
          <CommitField
            aria-labelledby={urlLabel}
            value={llm.baseUrl}
            placeholder={protocolDefault(llm.protocol).url}
            isMono
            maxLength={MAX_URL}
            problem={(text) => {
              const found = serviceUrlProblem(text.trim(), 'https', 'http');
              return found && t(`settings.voice.problems.${found}Http`);
            }}
            onCommit={(text) => changeLlm({ baseUrl: text.trim() })}
            trailing={
              <PresetMenu
                current={llm.baseUrl}
                onChoose={(preset) => changeLlm({ protocol: preset.protocol, baseUrl: preset.url })}
              />
            }
          />
        </SettingsRow>
        <KeyRow part="llm" label={t('settings.voice.llm.apiKey')} hasKey={hasKey} />
        <ModelRow llm={llm} hasKey={hasKey} onChange={(model) => changeLlm({ model })} />
        <TestRow
          part="llm"
          notReady={notReady}
          inputs={JSON.stringify([llm, hasKey, voice.proxy, voice.activeStyle])}
          whenSaved={choices.whenSaved}
        />
      </SettingsGroup>
      <Disclosure title={t('settings.voice.advanced')} className={styles.advanced}>
        <SettingsGroup className={styles.advancedGroup}>
          <LlmLimitsRows llm={llm} onChange={changeLlm} />
        </SettingsGroup>
      </Disclosure>
    </div>
  );
}
