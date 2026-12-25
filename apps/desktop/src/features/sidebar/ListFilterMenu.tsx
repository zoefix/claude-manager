import { ListFilter } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { headlessCommand, providersOf } from '@/features/claudeChat/provider';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import styles from './ConversationSidebar.module.css';
import { setShowHeadless } from './sidebarStore';

const HEADLESS = 'headless';

/**
 * What the list leaves out, beside the search: conversations that ran headless (`claude -p`,
 * `codex exec` — scripts, the tasks other accounts hand out) stay hidden until the person asks,
 * per account.
 */
export function ListFilterMenu({
  account,
  showHeadless,
  hiddenHeadless,
}: {
  account: InstanceView['instance'];
  showHeadless: boolean;
  /** How many of them are left out now. */
  hiddenHeadless: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <MenuTrigger>
      <IconButton
        label={t('sidebar.filter.label')}
        icon={<ListFilter />}
        size="small"
        className={showHeadless ? styles.filterOn : styles.filter}
      />
      <Menu
        placement="bottom end"
        aria-label={t('sidebar.filter.label')}
        selectionMode="multiple"
        // One switch: the list behind it shows the change at once.
        shouldCloseOnSelect
        selectedKeys={showHeadless ? [HEADLESS] : []}
        onSelectionChange={(keys) =>
          setShowHeadless(account.id, keys === 'all' || keys.has(HEADLESS))
        }
      >
        <MenuItem
          id={HEADLESS}
          textValue={t('sidebar.filter.showHeadless')}
          detail={
            hiddenHeadless > 0
              ? t('sidebar.filter.hidden', { count: hiddenHeadless })
              : t('sidebar.filter.headlessHint', {
                  commands: format.list(providersOf(account).map(headlessCommand)),
                })
          }
        >
          {t('sidebar.filter.showHeadless')}
        </MenuItem>
      </Menu>
    </MenuTrigger>
  );
}
