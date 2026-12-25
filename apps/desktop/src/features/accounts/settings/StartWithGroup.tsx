import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import {
  type StartSide,
  setBothSidesReminder,
  setStartWith,
  useUiPreferences,
} from '@/app/uiPreferences';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsRow } from '@/ui/SettingsGroup';
import { SettingsPart } from '@/ui/SettingsPart';
import { Switch } from '@/ui/Switch';

type StartWith = StartSide | 'ask';
const CHOICES: readonly StartWith[] = ['ask', 'desktop', 'terminal'];

/**
 * Which side Start opens for this account, and whether opening the other side while one is in
 * use asks first. Only where 桌面版 can show: elsewhere Start has nothing to choose.
 */
export function StartWithGroup({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const host = useHost();
  const { startWith, bothSidesReminderOff } = useUiPreferences();
  const startId = useId();
  const remindId = useId();
  const { id } = view.instance;
  if (!desktopAppFor(host).isSupported) return null;
  const choice: StartWith = startWith[id] ?? 'ask';

  return (
    <SettingsPart
      title={t('accountSettings.provider.openWith')}
      footer={t('startChoice.settings.footer')}
    >
      <SettingsRow label={t('startChoice.settings.startWith')} labelId={startId}>
        <Select<StartWith>
          aria-labelledby={startId}
          value={choice}
          onChange={(next) => setStartWith(id, next === 'ask' ? undefined : next)}
          width="auto"
        >
          {CHOICES.map((item) => (
            <SelectItem key={item} id={item}>
              {t(`startChoice.settings.${item}`)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
      <SettingsRow label={t('startChoice.settings.remind')} labelId={remindId}>
        <Switch
          aria-labelledby={remindId}
          isSelected={bothSidesReminderOff[id] !== true}
          onChange={(isOn) => setBothSidesReminder(id, isOn)}
        />
      </SettingsRow>
    </SettingsPart>
  );
}
