import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useDaemonEvents } from '@/ipc/DaemonProvider';
import { showToast } from '@/ui/Toast';

/** 「已自動送出一份回報」 whenever an account's agent sends one, with a way to see what went. */
export function useClaudeReportToasts(): void {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  useDaemonEvents((event) => {
    if (event.event !== 'feedback.claudeSent') return;
    const report = event.data;
    showToast(
      {
        title: t('feedback.claude.toast.title'),
        description: t('feedback.claude.toast.description', {
          account: report.account,
          summary: report.title,
        }),
        action: {
          label: t('feedback.claude.toast.view'),
          onAction: () => dialogs.open({ kind: 'claudeReport', id: report.id }),
        },
      },
      { timeout: 12_000 },
    );
  });
}
