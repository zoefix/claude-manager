import { type LucideIcon, Shield, Zap } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BuildPlace } from '@/ipc/types';
import { isWindows } from '@/lib/platform';

/**
 * The account's 任務引擎 (docs/host-builds.md): builds, tests and package installs run on this
 * computer, which keeps the account's Linux for its agents alone, or stay sandboxed in Linux.
 * One choice for the whole account, offered under the chat box and in the account's settings.
 */
export const ENGINES: readonly BuildPlace[] = ['host', 'linux'];

export const ENGINE_GLYPHS: Record<BuildPlace, LucideIcon> = { host: Zap, linux: Shield };

type Worded = 'hostTag' | 'hostDetail' | 'linuxDetail' | 'changedHost' | 'changedLinux';

/** The words of each engine; Windows has its own only where a Mac is named. */
export function useEngineText() {
  const { t } = useTranslation();
  const windows = isWindows();
  const said = (key: Worded) => (windows ? t(`chat.build.windows.${key}`) : t(`chat.build.${key}`));
  const tag = (place: BuildPlace) =>
    place === 'host' ? said('hostTag') : t('chat.build.linuxTag');
  const detail = (place: BuildPlace) => said(place === 'host' ? 'hostDetail' : 'linuxDetail');
  return {
    name: (place: BuildPlace) => t(`chat.build.${place}`),
    tag,
    /** What assistive tech reads beside the name: the tag and what the engine does. */
    about: (place: BuildPlace) => t('chat.build.about', { tag: tag(place), detail: detail(place) }),
    changed: (place: BuildPlace) => said(place === 'host' ? 'changedHost' : 'changedLinux'),
  };
}
