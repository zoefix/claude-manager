import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { proxyAddress } from '@/features/proxies/proxyLink';
import { languageTag } from '@/i18n';
import { useProxies } from '@/ipc/queries';
import type { VoiceOutputLanguage, VoicePreferences } from '@/ipc/types';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import type { VoiceChoices } from './useVoice';

/** Named as the app's language setting names them, each in its own language. */
const LANGUAGES = [
  ['zh-TW', 'settings.general.languageZhTW'],
  ['zh-CN', 'settings.general.languageZhCN'],
  ['en', 'settings.general.languageEn'],
  ['ja', 'settings.general.languageJa'],
] as const satisfies readonly (readonly [Exclude<VoiceOutputLanguage, 'app'>, string])[];

type Toggle = 'restoreClipboard' | 'sounds' | 'muteWhileRecording' | 'showCapsule';
const TOGGLES: readonly Toggle[] = [
  'restoreClipboard',
  'sounds',
  'muteWhileRecording',
  'showCapsule',
];

/** The language polished text comes out in, what happens around pasting, and the way out. */
export function OutputGroup({
  voice,
  choices,
}: {
  voice: VoicePreferences;
  choices: VoiceChoices;
}) {
  const { t } = useTranslation();
  const { data: proxies } = useProxies();
  const languageLabel = useId();
  const proxyLabel = useId();
  const noteIds = useId();
  const set = (patch: Partial<VoicePreferences>) =>
    choices.change((current) => ({ ...current, ...patch }));
  const isKnownProxy =
    voice.proxy === 'direct' ||
    voice.proxy === 'system' ||
    (proxies ?? []).some((proxy) => proxy.id === voice.proxy);

  return (
    <SettingsGroup title={t('settings.voice.output.title')}>
      <SettingsRow label={t('settings.voice.output.language')} labelId={languageLabel}>
        <Select<VoiceOutputLanguage>
          aria-labelledby={languageLabel}
          value={voice.outputLanguage}
          onChange={(outputLanguage) => set({ outputLanguage })}
          width="auto"
        >
          <SelectItem id="app">{t('settings.voice.output.languageApp')}</SelectItem>
          {LANGUAGES.map(([language, key]) => {
            const name = t(key);
            return (
              <SelectItem key={language} id={language} textValue={name}>
                <span lang={languageTag(language)}>{name}</span>
              </SelectItem>
            );
          })}
        </Select>
      </SettingsRow>
      {TOGGLES.map((toggle) => {
        const label = t(`settings.voice.output.${toggle}`);
        // The label alone does not say that this mutes the whole computer.
        const note =
          toggle === 'muteWhileRecording'
            ? t('settings.voice.output.muteWhileRecordingNote')
            : undefined;
        const noteId = note && `${noteIds}-${toggle}`;
        return (
          <SettingsRow key={toggle} label={label} description={note} descriptionId={noteId}>
            <Switch
              aria-label={label}
              aria-describedby={noteId}
              isSelected={voice[toggle]}
              onChange={(isOn) => set({ [toggle]: isOn })}
            />
          </SettingsRow>
        );
      })}
      <SettingsRow
        label={t('settings.voice.output.proxy')}
        labelId={proxyLabel}
        description={t('settings.voice.output.proxyNote')}
      >
        <Select<string>
          aria-labelledby={proxyLabel}
          value={voice.proxy}
          onChange={(proxy) => set({ proxy })}
          width="auto"
        >
          <SelectItem id="direct">{t('settings.voice.output.proxyDirect')}</SelectItem>
          <SelectItem id="system">{t('settings.voice.output.proxySystem')}</SelectItem>
          {(proxies ?? []).map((proxy) => (
            <SelectItem
              key={proxy.id}
              id={proxy.id}
              textValue={proxy.name}
              detail={proxyAddress(proxy.host, proxy.port)}
            >
              {proxy.name}
            </SelectItem>
          ))}
          {!isKnownProxy && proxies && (
            <SelectItem id={voice.proxy}>{t('settings.voice.output.proxyMissing')}</SelectItem>
          )}
        </Select>
      </SettingsRow>
    </SettingsGroup>
  );
}
