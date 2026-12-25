import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useClaudeLaunchOptions } from '@/ipc/queries';
import type { ApiError, ClaudeLaunchOption, InstanceView } from '@/ipc/types';
import { SettingsPart } from '@/ui/SettingsPart';
import { usePendingInstancePatch } from '../usePendingInstancePatch';
import { LaunchOptionRow } from './LaunchOptionRow';
import { withOption } from './launchOptions';
import { RiskyOptionDialog } from './RiskyOptionDialog';

/**
 * Claude in Chrome needs the Claude extension in the account browser, which Google Chrome in the
 * account's Linux replaced: it is not offered, only shown while still on so that it can be turned
 * off.
 */
const CHROME = 'chrome';

/**
 * Claude Code flags this account adds to every new `claude` session, one switch per entry of
 * the daemon's catalog. Sessions already running keep the flags they started with.
 */
export function LaunchOptionsGroup({
  view,
  onChange,
  error = null,
}: {
  view: InstanceView;
  onChange: (claudeOptions: string[]) => void;
  /** Why the last change was refused. */
  error?: ApiError | null;
}) {
  const { t } = useTranslation();
  const catalog = useClaudeLaunchOptions();
  const pending = usePendingInstancePatch()(view.instance.id);
  const enabled = pending.claudeOptions ?? view.instance.claudeOptions;
  // Each change replaces the whole set, so the next one waits until this one is settled.
  const isSaving = pending.claudeOptions != null;
  const [asking, setAsking] = useState<ClaudeLaunchOption | null>(null);
  const [isAsking, setIsAsking] = useState(false);

  const turn = (option: ClaudeLaunchOption, isOn: boolean) =>
    onChange(withOption(enabled, option.id, isOn));

  const toggle = (option: ClaudeLaunchOption, isOn: boolean) => {
    if (isOn && option.isRisky) {
      setAsking(option);
      setIsAsking(true);
    } else {
      turn(option, isOn);
    }
  };

  const problem = catalog.data ? error : catalog.error && toApiError(catalog.error);
  if (!catalog.data && !problem) return null;
  return (
    <>
      <SettingsPart
        title={t('accountSettings.provider.launchOptions')}
        footer={catalog.data && t('accountSettings.launchOptions.footer')}
        notice={problem && <ErrorNotice error={problem} instanceId={view.instance.id} />}
      >
        {catalog.data?.map((option) => {
          const isOn = enabled.includes(option.id);
          if (option.id === CHROME && !isOn) return null;
          return (
            <LaunchOptionRow
              key={option.id}
              option={option}
              isOn={isOn}
              isReadOnly={isSaving}
              onChange={(next) => toggle(option, next)}
            />
          );
        })}
      </SettingsPart>
      {asking && (
        <RiskyOptionDialog
          option={asking}
          isOpen={isAsking}
          onOpenChange={setIsAsking}
          onConfirm={() => turn(asking, true)}
        />
      )}
    </>
  );
}
