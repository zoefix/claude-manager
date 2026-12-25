import type { TFunction } from 'i18next';
import { FolderSearch, ShieldCheck } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { useHost } from '@/ipc/DaemonProvider';
import type { FeedbackItem, InstanceView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import styles from './AttachmentList.module.css';
import { type AttachmentGroup, groupItems, isOlderCopy } from './attachments';

export interface AttachmentListProps {
  items: readonly FeedbackItem[];
  folder: string;
  selection: ReadonlySet<string>;
  onToggle: (names: readonly string[], isSelected: boolean) => void;
  includeDumps: boolean;
  onIncludeDumpsChange: (include: boolean) => void;
  instances: readonly InstanceView[];
}

/** The cleaned files a report can carry, by group, each with its size and a box to leave it out. */
export function AttachmentList({
  items,
  folder,
  selection,
  onToggle,
  includeDumps,
  onIncludeDumpsChange,
  instances,
}: AttachmentListProps) {
  const { t } = useTranslation();
  const host = useHost();
  const groups = groupItems(items);
  const regular = groups.filter((group) => group.id !== 'dumps');
  const dumps = groups.find((group) => group.id === 'dumps');
  return (
    <div className={styles.list}>
      <div className={styles.groups}>
        {regular.map((group) => (
          <Group
            key={group.key}
            group={group}
            selection={selection}
            onToggle={onToggle}
            instances={instances}
          />
        ))}
      </div>
      {dumps && (
        <div className={styles.dumps} data-included={includeDumps || undefined}>
          <Checkbox
            isSelected={includeDumps}
            onChange={onIncludeDumpsChange}
            description={t('feedback.attachments.dumpsHint')}
          >
            {t('feedback.attachments.dumps')}
          </Checkbox>
          {includeDumps && (
            <Group
              group={dumps}
              selection={selection}
              onToggle={onToggle}
              instances={instances}
              isBare
            />
          )}
        </div>
      )}
      <div className={styles.privacy}>
        <ShieldCheck aria-hidden="true" className={styles.shield} />
        <p>{t('feedback.attachments.privacy')}</p>
        <Button
          size="small"
          variant="plain"
          icon={<FolderSearch />}
          onPress={() => void host.revealInFinder(folder)}
        >
          {t(
            isWindows()
              ? 'feedback.attachments.windows.showFiles'
              : 'feedback.attachments.showFiles',
          )}
        </Button>
      </div>
    </div>
  );
}

function Group({
  group,
  selection,
  onToggle,
  instances,
  isBare,
}: {
  group: AttachmentGroup;
  selection: ReadonlySet<string>;
  onToggle: AttachmentListProps['onToggle'];
  instances: readonly InstanceView[];
  /** Without its own header, under a heading that already names it. */
  isBare?: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const headingId = useId();
  const names = group.items.map((item) => item.name);
  const chosen = names.filter((name) => selection.has(name));
  const size = group.items.reduce((sum, item) => sum + item.size, 0);
  const title = groupTitle(group, instances, t);
  return (
    <section className={styles.group} aria-labelledby={isBare ? undefined : headingId}>
      {!isBare && (
        <div className={styles.groupHeader}>
          <Checkbox
            isSelected={chosen.length === names.length}
            isIndeterminate={chosen.length > 0 && chosen.length < names.length}
            onChange={(isSelected) => onToggle(names, isSelected)}
            aria-label={t('feedback.attachments.selectGroup', { group: title })}
          />
          <h4 id={headingId} className={styles.groupTitle}>
            {title}
          </h4>
          <span className={styles.size}>{format.bytes(size)}</span>
        </div>
      )}
      <ul className={styles.items} data-bare={isBare || undefined}>
        {group.items.map((item) => (
          <li key={item.name} className={styles.item}>
            <Checkbox
              className={styles.itemCheck}
              isSelected={selection.has(item.name)}
              onChange={(isSelected) => onToggle([item.name], isSelected)}
            >
              <span className={styles.itemText}>
                <span>{itemTitle(item, t)}</span>
                <ItemDetail item={item} />
              </span>
            </Checkbox>
            <span className={styles.size}>{format.bytes(item.size)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function ItemDetail({ item }: { item: FeedbackItem }) {
  const { t } = useTranslation();
  const format = useFormat();
  const parts: string[] = [];
  if (item.date) {
    parts.push(
      new Intl.DateTimeFormat(format.locale, { month: 'short', day: 'numeric' }).format(
        new Date(`${item.date}T12:00:00`),
      ),
    );
  }
  if (isOlderCopy(item)) parts.push(t('feedback.attachments.older'));
  if (item.truncated) parts.push(t('feedback.attachments.truncated'));
  if (item.redactions > 0) {
    parts.push(t('feedback.attachments.masked', { count: item.redactions }));
  }
  return parts.length > 0 ? <span className={styles.itemDetail}>{parts.join(' · ')}</span> : null;
}

export function itemTitle(item: FeedbackItem, t: TFunction): string {
  switch (item.kind) {
    case 'crashReport':
      return t('feedback.attachments.items.crashReport', { process: item.process ?? '?' });
    case 'crashDump':
      return t('feedback.attachments.items.crashDump', { process: item.process ?? '?' });
    default:
      return t(`feedback.attachments.items.${item.kind}`);
  }
}

export function groupTitle(
  group: AttachmentGroup,
  instances: readonly InstanceView[],
  t: TFunction,
): string {
  if (group.id !== 'account') return t(`feedback.attachments.groups.${group.id}`);
  const view = instances.find((candidate) => candidate.instance.id === group.instance);
  if (!view) return t('feedback.attachments.groups.unknownAccount');
  return t('feedback.account.option', {
    name: view.instance.name,
    command: commandOf(view),
  });
}
