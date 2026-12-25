import { EngineSettingsGroup } from '@/features/engines/EngineSettingsGroup';
import { ClaudeVersionGroup } from '../ClaudeVersionGroup';
import { LaunchOptionsGroup } from '../launchOptions/LaunchOptionsGroup';
import { StartWithGroup } from '../StartWithGroup';
import { useInstanceUpdate } from '../useInstanceUpdate';
import type { ProviderSettingsProps } from './providerSettings';

/** Claude in an account's settings: its two sign-ins, how it opens, and what it runs. */
export function ClaudeSettings({ view, head, action }: ProviderSettingsProps) {
  const update = useInstanceUpdate(view);
  return (
    <>
      {head}
      <EngineSettingsGroup view={view} action={action} />
      <StartWithGroup view={view} />
      <LaunchOptionsGroup
        view={view}
        onChange={(claudeOptions) => update.apply({ claudeOptions })}
        error={update.error}
      />
      <ClaudeVersionGroup view={view} />
    </>
  );
}
