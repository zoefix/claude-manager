import { Plus, Users } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { SHORTCUTS } from '@/app/shortcuts';
import { useFreshQuota } from '@/features/quota/useFreshQuota';
import { useInstances } from '@/ipc/queries';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useListMotion } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { ListGroup } from '@/ui/List';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import { Tooltip } from '@/ui/Tooltip';
import { AccountRow } from './AccountRow';
import { isActive } from './accountStatus';
import styles from './OverviewPage.module.css';
import { useAccountInFront } from './quota/useAccountInFront';

export function OverviewPage() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const { data: instances } = useInstances();
  const accounts = instances ?? [];
  const running = accounts.filter((view) => isActive(view.status.state)).length;
  const rows = useListMotion(instances, (view) => view.instance.id);
  const inFront = useAccountInFront(accounts);
  useFreshQuota(inFront.view);

  const addAccount = (
    <Tooltip content={t('overview.addAccount')} shortcut={SHORTCUTS.newAccount.display}>
      <Button
        variant="primary"
        icon={<Plus />}
        onPress={() => dialogs.open({ kind: 'newAccount' })}
      >
        {t('overview.addAccount')}
      </Button>
    </Tooltip>
  );

  return (
    <PageLayout
      header={
        <PageHeader
          title={t('overview.title')}
          meta={running > 0 ? t('overview.running', { count: running }) : undefined}
          actions={accounts.length > 0 ? addAccount : undefined}
        />
      }
    >
      {instances === undefined && <SkeletonRows label={t('overview.loading')} lead="avatar" />}
      {instances !== undefined && accounts.length === 0 && (
        <EmptyState
          icon={<Users />}
          title={t('overview.emptyTitle')}
          description={t('overview.emptyDescription')}
          actions={addAccount}
        />
      )}
      {accounts.length > 0 && (
        <ListGroup {...rows.listProps} className={styles.list} aria-label={t('overview.list')}>
          {rows.entries.map((entry) => (
            <AccountRow
              key={entry.key}
              view={entry.item}
              looking={inFront.lookingProps(entry.item.instance.id)}
              motion={rows.rowProps(entry)}
            />
          ))}
        </ListGroup>
      )}
    </PageLayout>
  );
}
