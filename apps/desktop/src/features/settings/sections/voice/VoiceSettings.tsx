import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import shared from '@/features/settings/sections/settings.module.css';
import type { VoicePreferences } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { isWindows } from '@/lib/platform';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot, type StatusTone } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import { AccessGroup } from './AccessGroup';
import { AsrGroup } from './AsrGroup';
import { HotkeyGroup, useHotkeyText } from './HotkeyGroup';
import { LlmGroup } from './LlmGroup';
import { OutputGroup } from './OutputGroup';
import { StylesGroup } from './StylesGroup';
import type { HotkeyState } from './shell';
import { shippedTexts } from './styleList';
import { TryGroup } from './TryGroup';
import { useVoiceChoices, useVoiceStatus, type VoiceChoices } from './useVoice';
import { useVoiceAccess } from './useVoiceAccess';
import styles from './VoiceSettings.module.css';

const HOTKEY_TONE: Record<Exclude<HotkeyState, 'off' | 'unknown'>, StatusTone> = {
  active: 'ok',
  needsAccessibility: 'warn',
  invalid: 'warn',
  failed: 'danger',
};

/** Under the switch: what voice input does while off, and whether the hotkey works while on. */
function SwitchNote({
  voice,
  hotkey,
}: {
  voice: VoicePreferences;
  hotkey: HotkeyState | undefined;
}) {
  const { t } = useTranslation();
  const hotkeyText = useHotkeyText();
  if (!voice.enabled) return <span>{t('settings.voice.enabledNote')}</span>;
  if (!hotkey || hotkey === 'off' || hotkey === 'unknown') {
    return <span>{t('settings.voice.enabledNote')}</span>;
  }
  const text =
    hotkey === 'active'
      ? t('settings.voice.hotkeyState.active', { hotkey: hotkeyText.text(voice.hotkey) })
      : t(`settings.voice.hotkeyState.${hotkey}`);
  return (
    <span key={hotkey} className={styles.state} data-tone={HOTKEY_TONE[hotkey]}>
      <StatusDot tone={HOTKEY_TONE[hotkey]} size="small" />
      <span>{text}</span>
    </span>
  );
}

/**
 * 「設定 › 語音輸入」 (`docs/voice-input.md`): the switch and what the system must allow, the
 * hotkey, the two services and their keys, the polishing styles with a place to try them, and
 * what happens around the text. Everything but the switch waits until voice input is on.
 */
export function VoiceSettings() {
  const { t } = useTranslation();
  const choices = useVoiceChoices();
  const status = useVoiceStatus();
  const access = useVoiceAccess();
  const switchNoteId = useId();
  const { voice } = choices;

  if (!voice) {
    return (
      <div className={shared.stack}>
        <SettingsGroup>
          <SettingsRow label={t('settings.voice.enabled')} aria-busy="true">
            <span className={shared.placeholder} data-size="switch" />
            <span className="visually-hidden" role="status">
              {t('common.loading')}
            </span>
          </SettingsRow>
        </SettingsGroup>
      </div>
    );
  }

  const turn = (enabled: boolean) => {
    choices.change((current) => ({ ...current, enabled }));
    // The design asks for Accessibility when voice input is turned on, never at launch.
    if (enabled && !isWindows() && access.access?.accessibility === 'denied') {
      access.request.mutate('accessibility');
    }
  };

  return (
    <div className={shared.stack}>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.voice.enabled')}
          description={<SwitchNote voice={voice} hotkey={access.access?.hotkey} />}
          descriptionId={switchNoteId}
        >
          <Switch
            aria-label={t('settings.voice.enabled')}
            aria-describedby={switchNoteId}
            isSelected={voice.enabled}
            onChange={turn}
          />
        </SettingsRow>
      </SettingsGroup>
      <Collapse isOpen={voice.enabled} gap="20px">
        <Groups voice={voice} choices={choices} status={status} access={access} />
      </Collapse>
    </div>
  );
}

/**
 * Whether a key is stored, undefined while that is read. Unreadable counts as missing: typing
 * a new one in is the way forward, and saving it says what is wrong if it still fails.
 */
function hasKey(
  status: ReturnType<typeof useVoiceStatus>,
  key: 'hasAsrKey' | 'hasLlmKey',
): boolean | undefined {
  if (status.data) return status.data[key];
  return status.error ? false : undefined;
}

function Groups({
  voice,
  choices,
  status,
  access,
}: {
  voice: VoicePreferences;
  choices: VoiceChoices;
  status: ReturnType<typeof useVoiceStatus>;
  access: ReturnType<typeof useVoiceAccess>;
}) {
  return (
    <div className={shared.stack}>
      <AccessGroup access={access} />
      <HotkeyGroup choices={{ ...choices, voice }} />
      <AsrGroup voice={voice} choices={choices} hasKey={hasKey(status, 'hasAsrKey')} />
      <LlmGroup voice={voice} choices={choices} hasKey={hasKey(status, 'hasLlmKey')} />
      <StylesGroup
        voice={voice}
        choices={choices}
        shipped={shippedTexts(status.data?.builtinStyles)}
      />
      <TryGroup voice={voice} choices={choices} />
      <OutputGroup voice={voice} choices={choices} />
    </div>
  );
}
