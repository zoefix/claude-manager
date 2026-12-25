import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { useMemo } from 'react';
import { useDialogs } from '@/app/dialogs';
import { getUiPreferences, type StartSide } from '@/app/uiPreferences';
import { offersDesktopApp } from '@/features/claudeChat/provider';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { isActive } from '../accountStatus';
import { desktopStatusesOf } from '../desktop/desktopStatuses';
import { desktopIsPreparing } from '../desktop/desktopText';
import { openDesktop } from '../desktop/openDesktop';
import { rememberStartChosen } from './startMemory';
import { bothSidesGate } from './useBothSides';

type Report = (error: unknown) => void;

/**
 * Starting an account because the person pressed Start: it opens the side the account
 * remembers, or asks which. Where 桌面版 can't show, for an account whose agents have none, and
 * for one already on its way, Start only boots its sandbox, as it always has. Starts made for
 * something else (a conversation, a 協作 task, Restart) go straight to the daemon and never come
 * here.
 */
export function useStartAccount() {
  const client = useDaemon();
  const host = useHost();
  const dialogs = useDialogs();
  const navigate = useNavigate();
  const queries = useQueryClient();

  return useMemo(() => {
    const bridge = desktopAppFor(host);
    const store = desktopStatusesOf(bridge);

    const boot = (view: InstanceView, report: Report) =>
      void client.call('instance.start', { instance: view.instance.id, wait: false }).catch(report);

    const sides: Record<StartSide, (view: InstanceView, report: Report) => void> = {
      // Opening 桌面版 starts the account too; conversations still running here hear first.
      desktop: (view, report) => {
        const { id, slot } = view.instance;
        rememberStartChosen(id);
        bothSidesGate(dialogs, host, id, slot).beforeDesktop(
          () => void openDesktop(bridge, store, id, report),
        );
      },
      // The workspace is where 終端機版 lives: it comes on screen, ready for a conversation.
      terminal: (view, report) => {
        rememberStartChosen(view.instance.id);
        boot(view, report);
        void navigate({ to: '/accounts/$slot', params: { slot: view.instance.slot } });
      },
    };

    const start = (given: InstanceView, report: Report) => {
      const { id } = given.instance;
      // The account as it is now: a notice or toast may have been showing for a while.
      const instances = queries.getQueryData<InstanceView[]>(queryKeys.instances);
      const view = instances?.find((candidate) => candidate.instance.id === id) ?? given;
      const hasSides = bridge.isSupported && offersDesktopApp(view.instance);
      if (isActive(view.status.state) || !hasSides) {
        boot(view, report);
        return;
      }
      const side = getUiPreferences().startWith[id];
      // A remembered 桌面版 that can't open now asks instead, and the card says why.
      if (side === 'terminal' || (side === 'desktop' && !desktopIsPreparing(store.get(id)))) {
        sides[side](view, report);
        return;
      }
      dialogs.open({ kind: 'startChoice', instanceId: id });
    };

    return { start, boot, open: sides };
  }, [client, host, dialogs, navigate, queries]);
}
