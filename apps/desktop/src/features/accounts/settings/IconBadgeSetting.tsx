import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { hasDesktopApp, providerName, providersOf } from '@/features/claudeChat/provider';
import { usePreferenceChoices } from '@/features/settings/sections/usePreferenceChoices';
import type { InstanceView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { useNames } from './useNames';

/**
 * This account's Dock or taskbar icons without its avatar. A preference rather than part of the
 * account (`desktopIconAvatarHidden`); the switch for all accounts (設定 › 外觀) comes first.
 */
export function IconBadgeSetting({ instance }: Pick<InstanceView, 'instance'>) {
  const { t } = useTranslation();
  const { preferences, change } = usePreferenceChoices();
  const descriptionId = useId();
  const nameAll = useNames();
  if (!preferences) return null;
  const { id } = instance;
  const hidden = preferences.desktopIconAvatarHidden;
  const desktopApps = providersOf(instance).filter(hasDesktopApp).map(providerName);
  const label = t('accountSettings.iconBadge.hide');
  const description = !preferences.desktopIconAvatar
    ? 'accountSettings.iconBadge.offForAll'
    : isWindows()
      ? 'accountSettings.iconBadge.windows.description'
      : 'accountSettings.iconBadge.description';

  return (
    <SettingsRow
      label={label}
      description={t(description, { apps: nameAll([...desktopApps, 'Chrome']) })}
      descriptionId={descriptionId}
    >
      <Switch
        aria-label={label}
        aria-describedby={descriptionId}
        isDisabled={!preferences.desktopIconAvatar}
        isSelected={hidden.includes(id)}
        onChange={(isHidden) =>
          // The patch replaces the whole set.
          change({
            desktopIconAvatarHidden: isHidden
              ? [...hidden, id]
              : hidden.filter((other) => other !== id),
          })
        }
      />
    </SettingsRow>
  );
}
