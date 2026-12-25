import { ChevronDown, Laptop } from 'lucide-react';
import { Button, Focusable, Menu, MenuSection, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { isThisComputer } from '@/features/workspace/thisComputer';
import { useFolderPick } from '@/features/workspace/useFolderPick';
import { useOpenTab } from '@/features/workspace/useOpenTab';
import { useFolders, useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { baseName, parentPath, tildePath } from '@/lib/paths';
import { announce } from '@/ui/LiveRegion';
import type { Draft } from '../branch/branchActions';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import {
  ChatMenuHeader,
  ChatMenuItem,
  ChatMenuSeparator,
  ChatPopover,
  menuClass,
} from '../kit/ChatMenu';
import { ChatTooltip } from '../kit/ChatTooltip';
import { ICON_SM, ICON_XS } from '../kit/icons';
import styles from '../PromptFooter.module.css';
import { useIsUntouchedTab } from '../unusedTab';
import { moveToFolder } from './folderMove';

const MAX_RECENT = 6;
const RECENT_PREFIX = 'recent:';
const CHOOSE = 'choose';
const THIS_COMPUTER = 'this-computer';

interface ChipProps {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** What waits in the box, carried along when the conversation moves. */
  readDraft: () => Draft | null;
}

/** What the chip says: "This computer", or the folder's name, with the path for the tooltip. */
function usePlace(cwd: string) {
  const { t } = useTranslation();
  const { data: folders } = useFolders();
  const path = tildePath(cwd);
  const onThisComputer = isThisComputer(cwd, folders);
  return {
    path,
    onThisComputer,
    name: onThisComputer ? t('tabs.thisComputer') : baseName(cwd),
    label: onThisComputer ? t('tabs.thisComputer') : t('chat.folder.label', { path }),
  };
}

function FolderLabel({ cwd }: { cwd: string }) {
  const { t } = useTranslation();
  const place = usePlace(cwd);
  return (
    <ChatTooltip
      content={place.path}
      description={place.onThisComputer ? t('tabs.thisComputerHint') : undefined}
    >
      <Focusable>
        <span role="img" className={styles.control} data-kind="folder" aria-label={place.label}>
          <Laptop {...ICON_SM} className={styles.glyph} />
          <span className={styles.folderName}>{place.name}</span>
        </span>
      </Focusable>
    </ChatTooltip>
  );
}

/** The folders this account can open, the current one first, and a way to choose another. */
function FolderMenu({
  tabId,
  view,
  cwd,
  isOpen,
  onOpenChange,
  readDraft,
}: ChipProps & { view: InstanceView; cwd: string }) {
  const { t } = useTranslation();
  const tabs = useOpenTab(view);
  const pick = useFolderPick(view);
  const place = usePlace(cwd);
  // "This computer" has a row of its own above the projects.
  const recent = [
    ...(place.onThisComputer ? [] : [cwd]),
    ...tabs.recentFolders.filter((folder) => folder !== cwd),
  ].slice(0, MAX_RECENT);

  const move = (folder: string) => {
    if (folder === cwd || !moveToFolder(tabId, folder, readDraft())) return;
    announce(t('chat.folder.moved', { folder: baseName(folder) }));
  };
  const onAction = (key: string) => {
    if (key === CHOOSE) {
      void pick().then((folder) => folder && move(folder));
    } else if (key === THIS_COMPUTER) {
      if (!place.onThisComputer) void tabs.thisComputer().then((folder) => folder && move(folder));
    } else if (key.startsWith(RECENT_PREFIX)) {
      move(key.slice(RECENT_PREFIX.length));
    }
  };

  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip content={place.path} description={t('chat.folder.moveHint')} isDisabled={isOpen}>
        <Button className={styles.control} data-kind="folder" aria-label={place.label}>
          <Laptop {...ICON_SM} className={styles.glyph} />
          <span className={styles.folderName}>{place.name}</span>
          <ChevronDown {...ICON_XS} className={styles.chevron} />
        </Button>
      </ChatTooltip>
      <ChatPopover placement="top start" offset={4} width={280}>
        <Menu
          aria-label={t('chat.folder.menu')}
          className={menuClass}
          onAction={(key) => onAction(String(key))}
        >
          <MenuSection
            aria-label={t('tabs.thisComputer')}
            selectionMode="single"
            selectedKeys={place.onThisComputer ? [THIS_COMPUTER] : []}
          >
            <ChatMenuItem
              id={THIS_COMPUTER}
              label={t('tabs.thisComputer')}
              description={t('tabs.thisComputerShort')}
            />
          </MenuSection>
          {recent.length > 0 && <ChatMenuSeparator />}
          <MenuSection
            aria-label={t('tabs.recentFolders')}
            selectionMode="single"
            selectedKeys={place.onThisComputer ? [] : [`${RECENT_PREFIX}${cwd}`]}
          >
            {recent.length > 0 && <ChatMenuHeader>{t('tabs.recentFolders')}</ChatMenuHeader>}
            {recent.map((folder) => (
              <ChatMenuItem
                key={folder}
                id={`${RECENT_PREFIX}${folder}`}
                label={baseName(folder)}
                description={tildePath(parentPath(folder))}
              />
            ))}
          </MenuSection>
          <ChatMenuSeparator />
          <ChatMenuItem id={CHOOSE} label={t('tabs.chooseFolder')} />
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}

/**
 * Where the conversation runs. Until its first message, it can move to another folder this
 * account can see; after that it only says where it is.
 */
export function FolderChip(props: ChipProps) {
  const cwd = useTerminalStore((state) => state.tabs[props.tabId]?.cwd);
  const slot = useTerminalStore((state) => state.tabs[props.tabId]?.slot);
  const view = useInstanceBySlot(slot ?? 0);
  const isUnsaid = useIsUntouchedTab(props.tabId);
  const isWorking = useChatStore((state) => isBusy(state.chats[props.tabId]));
  if (cwd === undefined) return null;
  if (!view || !isUnsaid || isWorking) return <FolderLabel cwd={cwd} />;
  return <FolderMenu {...props} view={view} cwd={cwd} />;
}
