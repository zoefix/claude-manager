// What a person opens beside an open 桌面版 waits for the reminder about using both at once
// (`useBothSides`). 桌面版 is Claude's: a conversation with an agent that has no such app has no
// other side to be reminded of.
import type { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { hasDesktopApp, type SaidProvider } from '@/features/claudeChat/provider';

/** Opens a conversation with `provider`: at once, or once the reminder was answered. */
export function openBesideDesktop(
  sides: Pick<ReturnType<typeof useBothSides>, 'beforeTab'>,
  provider: SaidProvider,
  open: () => void,
): void {
  if (hasDesktopApp(provider)) sides.beforeTab(open);
  else open();
}
