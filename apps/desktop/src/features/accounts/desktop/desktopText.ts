import type { TFunction } from 'i18next';
import { offersDesktopApp } from '@/features/claudeChat/provider';
import type { DesktopStatus } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { isBusy, missingDisk } from '../accountStatus';

/** Claude Desktop is on its way: the account starts, the app installs, or its windows open. */
export function desktopIsPreparing(status: DesktopStatus | null): boolean {
  return (
    status?.phase === 'starting' || status?.phase === 'installing' || status?.phase === 'opening'
  );
}

/**
 * What the line says, and the download so far, which a narrow row keeps whole; there `short`
 * takes the label's place.
 */
export interface DesktopStatusText {
  label: string;
  short: string | null;
  amount: string | null;
}

/** The line under the account while Claude Desktop gets ready; nothing once it is up or gone. */
export function desktopStatusText(
  status: DesktopStatus | null,
  t: TFunction,
  bytes: (count: number) => string,
): DesktopStatusText | null {
  switch (status?.phase) {
    case 'starting':
      return { label: t('desktopApp.states.starting'), short: null, amount: null };
    case 'opening':
      return { label: t('desktopApp.states.opening'), short: null, amount: null };
    case 'installing': {
      const { received, total } = status;
      if (!received) {
        return { label: t('desktopApp.states.installing'), short: null, amount: null };
      }
      const amount =
        total && total >= received
          ? t('desktopApp.amount', { received: bytes(received), total: bytes(total) })
          : t('desktopApp.amountReceived', { received: bytes(received) });
      return {
        label: t('desktopApp.states.installingLabel'),
        short: t('desktopApp.states.installingShort'),
        amount,
      };
    }
    default:
      return null;
  }
}

/**
 * Whether the row tells how to list conversations from elsewhere in Claude Desktop: while its
 * windows are up, until the person closes the tip once for all accounts.
 */
export function desktopShowsListTip(status: DesktopStatus | null, isDismissed: boolean): boolean {
  return status?.phase === 'running' && !isDismissed;
}

/**
 * Whether the row reminds a company seat to sign in to the company account: the company's checks
 * and plugins follow Claude Code's sign-in, or Claude Desktop's once its Code tab was used where
 * Claude Code has none (docs/monitoring.md〈桌面版〉), so without either Claude Desktop may be
 * blocked. Shown while Claude Desktop is on its way or up, on an account the company has managed
 * whose Linux is not on the seat now, until the person closes it for that account; an ended
 * sign-in has its own notice.
 */
export function desktopNeedsSeatSignIn(
  view: InstanceView,
  status: DesktopStatus | null,
  isDismissed: boolean,
): boolean {
  const isOpen = desktopIsPreparing(status) || status?.phase === 'running';
  return (
    isOpen &&
    view.managed === true &&
    !view.status.monitored &&
    !view.status.signInEnded &&
    !isDismissed
  );
}

/**
 * Whether the row explains a failed Claude Desktop. When the account itself could not start
 * for the same reason, or its disk is missing, the account's own notice already says so; one
 * that no longer has Claude has nothing to try again.
 */
export function desktopHasNotice(
  status: DesktopStatus | null,
  view: InstanceView,
): status is DesktopStatus & { error: NonNullable<DesktopStatus['error']> } {
  if (status?.phase !== 'failed' || !status.error || !offersDesktopApp(view.instance)) return false;
  const { state } = view.status;
  if (status.error.code === 'disk_missing' && missingDisk(view.status)) return false;
  return !(state.kind === 'failed' && state.error.code === status.error.code);
}

export interface DesktopAvailability {
  canStart: boolean;
  desktop: { supported: boolean; busy: boolean };
}

/**
 * Opening needs an account that has Claude, up or able to start; while it stops, is deleted or
 * moved, or while Claude Desktop is already on its way, there is nothing to press.
 */
export function desktopIsDisabled(view: InstanceView, actions: DesktopAvailability): boolean {
  const { kind } = view.status.state;
  if (!offersDesktopApp(view.instance)) return true;
  if (!actions.desktop.supported || actions.desktop.busy) return true;
  if (isBusy(view.status.state)) return true;
  return kind !== 'running' && kind !== 'starting' && !actions.canStart;
}
