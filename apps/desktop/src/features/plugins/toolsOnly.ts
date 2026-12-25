import { providersOf, takesPluginText } from '@/features/claudeChat/provider';
import type { InstanceView } from '@/ipc/types';

/** Whether one of the accounts picked for a plugin has conversations that get its tools alone. */
export function someGetToolsOnly(
  accounts: readonly InstanceView[],
  picked: readonly string[],
): boolean {
  return accounts.some(
    ({ instance }) =>
      picked.includes(instance.id) && providersOf(instance).some((of) => !takesPluginText(of)),
  );
}
