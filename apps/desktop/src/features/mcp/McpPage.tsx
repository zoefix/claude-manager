import { Plug, Plus } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstances, useMcpServers } from '@/ipc/queries';
import type { McpServer } from '@/ipc/types';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useListMotion } from '@/lib/motion/useListMotion';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { ListGroup } from '@/ui/List';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import { AccountServers } from './AccountServers';
import { AddMcpServerSheet } from './AddMcpServerSheet';
import { HostControlGroup } from './HostControlGroup';
import styles from './McpPage.module.css';
import { McpServerRow } from './McpServerRow';
import { McpServerSheet } from './McpServerSheet';
import { groupServers, isHostControl, sortServers, vmSource } from './mcpServer';
import { RemoveMcpServerDialog } from './RemoveMcpServerDialog';

/** Host and account MCP settings, with access kept within each server's source. */
export function McpPage() {
  const { t } = useTranslation();
  const windows = isWindows();
  const { data, error, refetch } = useMcpServers(true);
  const { data: instances } = useInstances();
  // Sheets and the dialog stay mounted while they close; a new add sheet starts empty.
  const [adding, setAdding] = useState({ isOpen: false, key: 0 });
  const [opened, setOpened] = useState<{ id: string; isOpen: boolean } | null>(null);
  const [removing, setRemoving] = useState<{ server: McpServer; isOpen: boolean } | null>(null);
  // Only the person's own recheck spins; the polling in the background stays quiet.
  const [rechecking, setRechecking] = useState(false);
  const accounts = instances ?? [];
  const everything = sortServers(data?.servers ?? []);
  // Claude Manager's own server has its own group, with its permissions and a stop button.
  const hostServer = everything.find(isHostControl);
  const servers = everything.filter((server) => !isHostControl(server));
  const groups = groupServers(servers, accounts);
  const hostMotion = useListMotion(data ? groups.host : undefined, (server) => server.id);
  const openedServer = opened && everything.find((server) => server.id === opened.id);
  const removingVm = removing && vmSource(removing.server);
  const removingOwner = accounts.find((view) => view.instance.id === removingVm?.instance);

  const remove = (server: McpServer) => {
    // One sheet or dialog at a time: the confirmation takes the sheet's place.
    setOpened((current) => current && { ...current, isOpen: false });
    setRemoving({ server, isOpen: true });
  };

  const computerHeading = useId();
  const accountsHeading = useId();

  const recheck = () => {
    setRechecking(true);
    void refetch().finally(() => setRechecking(false));
  };

  const rowProps = {
    accounts,
    onOpen: (target: McpServer) => setOpened({ id: target.id, isOpen: true }),
    onRemove: remove,
    onRecheck: recheck,
    isRechecking: rechecking,
  };

  const add = (
    <Button
      variant="primary"
      icon={<Plus />}
      onPress={() => setAdding((current) => ({ isOpen: true, key: current.key + 1 }))}
    >
      {t('mcp.add')}
    </Button>
  );

  return (
    <PageLayout
      header={
        <PageHeader
          title={t('mcp.title')}
          meta={servers.length > 0 ? t('mcp.count', { count: servers.length }) : undefined}
          actions={servers.length > 0 ? add : undefined}
        />
      }
    >
      {error && !data && (
        <ErrorNotice
          error={toApiError(error)}
          title={t('mcp.loadFailed')}
          retry={() => void refetch()}
        />
      )}
      {!data && !error && <SkeletonRows label={t('common.loading')} lead="icon" rows={4} />}
      {hostServer && (
        <HostControlGroup
          server={hostServer}
          accounts={accounts}
          onManageAccess={() => setOpened({ id: hostServer.id, isOpen: true })}
        />
      )}
      {data && servers.length === 0 && (
        <EmptyState
          icon={<Plug />}
          title={t('mcp.emptyTitle')}
          description={t(windows ? 'mcp.windows.emptyDescription' : 'mcp.emptyDescription')}
          actions={add}
        />
      )}
      {hostMotion.entries.length > 0 && (
        <section className={styles.section} aria-labelledby={computerHeading}>
          <header className={styles.sectionHeader}>
            <h2 id={computerHeading} className={styles.sectionTitle}>
              {t('mcp.sections.computer')}
            </h2>
            <p className={styles.sectionDescription}>{t('mcp.sections.computerDescription')}</p>
          </header>
          <ListGroup aria-label={t('mcp.list')} {...hostMotion.listProps}>
            {hostMotion.entries.map((entry) => (
              <McpServerRow
                key={entry.key}
                server={entry.item}
                {...rowProps}
                motion={hostMotion.rowProps(entry)}
              />
            ))}
          </ListGroup>
        </section>
      )}
      {groups.byAccount.length > 0 && (
        <section className={styles.section} aria-labelledby={accountsHeading}>
          <header className={styles.sectionHeader}>
            <h2 id={accountsHeading} className={styles.sectionTitle}>
              {t('mcp.sections.accounts')}
            </h2>
            <p className={styles.sectionDescription}>{t('mcp.sections.accountsDescription')}</p>
          </header>
          {groups.byAccount.map(({ account, servers: own }) => (
            <AccountServers
              key={account.instance.id}
              account={account}
              servers={own}
              rowProps={rowProps}
            />
          ))}
        </section>
      )}
      {opened && openedServer && (
        <McpServerSheet
          key={opened.id}
          server={openedServer}
          accounts={accounts}
          isOpen={opened.isOpen}
          onOpenChange={(isOpen) => setOpened((current) => current && { ...current, isOpen })}
          onRemove={remove}
        />
      )}
      {adding.key > 0 && (
        <AddMcpServerSheet
          key={adding.key}
          isOpen={adding.isOpen}
          onOpenChange={(isOpen) => setAdding((current) => ({ ...current, isOpen }))}
        />
      )}
      {removing && (
        <RemoveMcpServerDialog
          server={removing.server}
          sourceAccount={removingOwner?.instance.name}
          isDisabled={Boolean(removingVm) && removingOwner?.status.state.kind !== 'running'}
          isOpen={removing.isOpen}
          onOpenChange={(isOpen) => setRemoving((current) => current && { ...current, isOpen })}
        />
      )}
    </PageLayout>
  );
}
