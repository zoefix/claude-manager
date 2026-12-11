import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { hotkeyLabel } from '@/features/voice/hotkeyLabel';
import type { VoiceHotkey, VoiceMode } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { HotkeyRecorder, type Keycap } from '@/ui/HotkeyRecorder';
import { announce } from '@/ui/LiveRegion';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import {
  defaultHotkey,
  type HotkeyPlatform,
  heldHotkey,
  heldNames,
  hotkeyFromCapture,
  isSameHotkey,
} from './hotkey';
import { useHotkeySuspension } from './useHotkeySuspension';
import type { VoiceChoices } from './useVoice';
import styles from './VoiceSettings.module.css';

const MODES: readonly VoiceMode[] = ['auto', 'toggle', 'hold'];

/** The hotkey as the composer's microphone names it (`features/voice/hotkeyLabel`). */
export function useHotkeyText() {
  const { t } = useTranslation();
  const windows = isWindows();
  const platform: HotkeyPlatform = windows ? 'windows' : 'mac';
  const text = (hotkey: VoiceHotkey) => hotkeyLabel(hotkey, t, windows) ?? hotkey.key;
  const cap = (hotkey: VoiceHotkey): Keycap => ({ text: text(hotkey), spoken: text(hotkey) });
  return {
    platform,
    text,
    cap,
    held: (codes: readonly string[]): Keycap[] => {
      const held = heldHotkey(codes, platform);
      return held ? [{ text: text(held), spoken: heldNames(codes, platform).join(' ') }] : [];
    },
  };
}

export interface HotkeyGroupProps {
  choices: VoiceChoices & { voice: NonNullable<VoiceChoices['voice']> };
}

/** The key that starts talking, recorded by pressing it, and how it records. */
export function HotkeyGroup({ choices }: HotkeyGroupProps) {
  const { t } = useTranslation();
  const { voice, change } = choices;
  const hotkey = useHotkeyText();
  const keyLabelId = useId();
  const modeLabelId = useId();
  const [isListening, setListening] = useState(false);
  useHotkeySuspension(isListening);
  const fallback = defaultHotkey(hotkey.platform);
  const isDefault = isSameHotkey(voice.hotkey, fallback);
  const isFn = voice.hotkey.kind === 'single' && voice.hotkey.key === 'Fn';
  const windows = hotkey.platform === 'windows';

  const choose = (next: VoiceHotkey) => {
    change((current) => ({ ...current, hotkey: next }));
    announce(t('settings.voice.hotkey.saved', { keys: hotkey.text(next) }));
  };

  return (
    <SettingsGroup title={t('settings.voice.hotkey.title')}>
      <SettingsRow
        label={t('settings.voice.hotkey.key')}
        labelId={keyLabelId}
        className={styles.fieldRow}
        description={
          (!isDefault || (!windows && !isFn)) && (
            <span className={styles.links}>
              {!isDefault && (
                <Button variant="plain" size="small" onPress={() => choose(fallback)}>
                  {t('settings.voice.hotkey.restore')}
                </Button>
              )}
              {!windows && !isFn && (
                <Button
                  variant="plain"
                  size="small"
                  onPress={() => choose({ kind: 'single', key: 'Fn', modifiers: [] })}
                >
                  {t('settings.voice.hotkey.useFn')}
                </Button>
              )}
            </span>
          )
        }
      >
        <HotkeyRecorder
          aria-label={t('settings.voice.hotkey.recorderLabel', {
            keys: hotkey.text(voice.hotkey),
          })}
          value={[hotkey.cap(voice.hotkey)]}
          held={(codes) => hotkey.held(codes)}
          prompt={t('settings.voice.hotkey.prompt')}
          cancelHint={t('settings.voice.hotkey.cancelHint')}
          className={styles.recorder}
          onListeningChange={setListening}
          onCapture={(capture) => {
            const result = hotkeyFromCapture(capture, hotkey.platform);
            if ('problem' in result) {
              return t(
                windows
                  ? `settings.voice.hotkey.problems.windows.${result.problem}`
                  : `settings.voice.hotkey.problems.${result.problem}`,
              );
            }
            if (!isSameHotkey(result.hotkey, voice.hotkey)) choose(result.hotkey);
            return null;
          }}
        />
      </SettingsRow>
      <SettingsRow label={t('settings.voice.hotkey.mode')} labelId={modeLabelId}>
        <Select<VoiceMode>
          aria-labelledby={modeLabelId}
          value={voice.mode}
          onChange={(mode) => change((current) => ({ ...current, mode }))}
          width="auto"
        >
          {MODES.map((mode) => (
            <SelectItem
              key={mode}
              id={mode}
              textValue={t(`settings.voice.hotkey.modes.${mode}`)}
              description={t(`settings.voice.hotkey.modes.${mode}Note`)}
            >
              {t(`settings.voice.hotkey.modes.${mode}`)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
    </SettingsGroup>
  );
}
