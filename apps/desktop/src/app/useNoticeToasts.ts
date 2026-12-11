import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { terminalNoticeToast } from '@/features/crew/attention/terminalNotice';
import { switchedToast } from '@/features/crew/chat/takeOver/switchedToast';
import { leadNoticeToast } from '@/features/crew/handover/leadNotice';
import { quotaNoticeToast } from '@/features/crew/lineup/quota/quotaNotice';
import { dueNoticeToast } from '@/features/crew/rail/inbox/dueNotice';
import { useErrorActionResolver } from '@/features/errors/useErrorActions';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { guardNoticeText } from '@/features/folders/guardText';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon, useDaemonEvents, useHost } from '@/ipc/DaemonProvider';
import { isErrorCode } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, InstanceView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';

/** Turns daemon notices that aren't tied to a view into toasts. */
export function useNoticeToasts(): void {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const client = useDaemon();
  const host = useHost();
  const showError = useErrorToast();
  const resolve = useErrorActionResolver();
  const { locale } = useFormat();
  const switched = useRef(new Set<string>());
  useDaemonEvents((event) => {
    if (event.event === 'crew.goal') {
      const told = switchedToast(event.data, switched.current, t, Date.now());
      if (told) showToast(told, { timeout: 10_000 });
      return;
    }
    const guard = event.event === 'notice' ? guardNoticeText(event.data, t) : null;
    if (guard) {
      const { id, reveal } = guard;
      const action = id
        ? {
            label: t('guard.restore'),
            onAction: () =>
              void client
                .call('guard.restore', { id })
                .then(() => {
                  void queryClient.invalidateQueries({ queryKey: queryKeys.guard });
                  showToast({ title: t('guard.restoredShort'), tone: 'success' });
                })
                .catch((error: unknown) => showError(error)),
          }
        : reveal
          ? {
              label: t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder'),
              onAction: () => void host.revealInFinder(reveal),
            }
          : {
              label: t('guard.view'),
              onAction: () => void navigate({ to: '/folders', hash: 'guard' }),
            };
      showToast({
        title: guard.title,
        description: guard.description,
        tone: reveal ? 'error' : 'neutral',
        action,
      });
      return;
    }
    if (event.event !== 'notice') return;
    const notice = event.data;
    // About a crew worker, which may be an agent: no account view goes with it.
    const quota = quotaNoticeToast(notice, t, Date.now(), locale);
    if (quota) {
      showToast(quota, { timeout: 10_000 });
      return;
    }
    const due = dueNoticeToast(notice, t, (project, goal) => {
      void navigate({ to: '/team', search: { project, tab: 'chat', goal } });
    });
    if (due) {
      showToast(due, { timeout: 10_000 });
      return;
    }
    const held = terminalNoticeToast(notice, t, (search) => {
      void navigate({ to: '/team', search });
    });
    if (held) {
      showToast(held, { timeout: 15_000 });
      return;
    }
    const lead = leadNoticeToast(notice, t, Date.now(), locale);
    if (lead) {
      showToast(lead, { timeout: 15_000 });
      return;
    }
    const instances = queryClient.getQueryData<InstanceView[]>(queryKeys.instances);
    const view = instances?.find((candidate) => candidate.instance.id === notice.instance);
    if (!view) return;
    const name = view.instance.name;
    switch (notice.code) {
      case 'idle_stopped':
        showToast({
          title: t('notice.idleStopped', {
            name,
            minutes: Number(notice.params?.minutes ?? 30),
          }),
        });
        return;
      case 'access_ended': {
        const code = isErrorCode(notice.params?.reason) ? notice.params.reason : 'auth_required';
        const reason: ApiError = { code, message: code, params: { account: name } };
        const language = currentLanguage();
        const why = describeError(reason, language);
        const [fix] = resolve(reason, { instanceId: view.instance.id });
        // Only the company can change its rule, so the toast says what to do in place of a fix.
        const isCompanyRule = code === 'account_copy_restricted';
        const stop = language === 'en' ? '. ' : '。';
        showToast(
          {
            title: t('notice.accessEnded', { name }),
            description: isCompanyRule ? `${why.title}${stop}${why.hint}` : why.title,
            action: fix ? { label: fix.label, onAction: fix.onPress } : undefined,
          },
          isCompanyRule ? { timeout: 15000 } : undefined,
        );
        return;
      }
      case 'browser_memory_warning':
        showToast({
          title: t('notice.browserMemory.warningTitle', { name }),
          description: t('notice.browserMemory.warningHint'),
          tone: 'warn',
        });
        return;
      case 'browser_memory_page_stopped':
        showToast({
          title: t('notice.browserMemory.pageStoppedTitle', { name }),
          description: t('notice.browserMemory.pageStoppedHint'),
          tone: 'warn',
        });
        return;
      case 'browser_memory_closed':
        showToast({
          title: t('notice.browserMemory.closedTitle', { name }),
          description: t('notice.browserMemory.closedHint'),
          tone: 'error',
        });
        return;
      default:
        return;
    }
  });
}
