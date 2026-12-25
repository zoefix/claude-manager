import { FolderOpen, GitBranch, Laptop, Plus, SquareTerminal, Undo2 } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { isCopyBlocked } from '@/features/accounts/copyRestriction';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { canDo, providerName } from '@/features/claudeChat/provider';
import { projectKey } from '@/features/sidebar/projectPaths';
import { NewTabLabel } from '@/features/workspace/NewTabLabel';
import { useOfferedProviders } from '@/features/workspace/useOfferedProviders';
import { useOpenTab } from '@/features/workspace/useOpenTab';
import type { InstanceView } from '@/ipc/types';
import { baseName, parentPath, tildePath } from '@/lib/paths';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';

export interface NewTabMenuProps {
  view: InstanceView;
  /** Opens the conversation closed last again; null while there is none. */
  reopen?: (() => void) | null;
}

/**
 * The ＋ button: a Claude or shell tab or a worktree in the current folder, which the first item
 * names, the conversation closed last, then a new one somewhere else: on "This computer", in
 * another folder, or in a recent one. An account with Codex too offers a chat with either, and a
 * worktree for either; the keys are beside the one they open, whom the person chose last in that
 * folder.
 */
export function NewTabMenu({ view, reopen = null }: NewTabMenuProps) {
  const { t } = useTranslation();
  const tabs = useOpenTab(view);
  const cantStart = useCantStart(view);
  const { current, defaultFolder, usual } = tabs;
  const offered = useOfferedProviders(view, usual);
  const inWorktrees = offered.filter((provider) => canDo(provider, 'worktree'));
  const project = current.kind === 'project' ? current.path : null;
  // What does not open where the first item does says where it goes.
  const elsewhere = project === null && defaultFolder ? defaultFolder : undefined;
  const recent = tabs.recentFolders
    .filter((path) => project === null || projectKey(path) !== projectKey(project))
    .slice(0, 5);
  // Nothing opens in an account that can't start; the workspace says more.
  if (cantStart) {
    const why = isCopyBlocked(view.status) ? t('workspace.copyBlockedNote') : cantStart;
    return <IconButton label={why} icon={<Plus />} size="small" isDisabled />;
  }
  return (
    <MenuTrigger>
      <IconButton label={t('tabs.newTab')} icon={<Plus />} size="small" />
      <Menu placement="bottom start" aria-label={t('tabs.newTab')}>
        <MenuSection>
          {offered.map((provider) => (
            <MenuItem
              key={provider}
              id={provider}
              icon={<ProviderIcon provider={provider} />}
              shortcut={provider === usual ? SHORTCUTS.claudeTab.display : undefined}
              textValue={t('codex.chat.newTab', { name: providerName(provider) })}
              onAction={() => tabs.openDefault('claude', provider)}
            >
              <NewTabLabel tabs={tabs} folder={project}>
                {t('codex.chat.newTab', { name: providerName(provider) })}
              </NewTabLabel>
            </MenuItem>
          ))}
          {inWorktrees.map((provider) => (
            <MenuItem
              key={`${provider}Worktree`}
              id={`${provider}Worktree`}
              icon={<GitBranch />}
              textValue={t('tabs.newWorktreeTab', { name: providerName(provider) })}
              onAction={() => tabs.openWorktree(provider)}
            >
              <NewTabLabel tabs={tabs} folder={elsewhere}>
                {t('tabs.newWorktreeTab', { name: providerName(provider) })}
              </NewTabLabel>
            </MenuItem>
          ))}
          <MenuItem
            id="shell"
            icon={<SquareTerminal />}
            shortcut={SHORTCUTS.shellTab.display}
            textValue={t('tabs.newShellTab')}
            onAction={() => tabs.openDefault('shell')}
          >
            <NewTabLabel tabs={tabs} folder={current.kind === 'none' ? elsewhere : undefined}>
              {t('tabs.newShellTab')}
            </NewTabLabel>
          </MenuItem>
          <MenuItem
            id="reopen"
            icon={<Undo2 />}
            shortcut={SHORTCUTS.reopenTab.display}
            textValue={t('tabs.reopenClosed')}
            isDisabled={reopen === null}
            onAction={() => reopen?.()}
          >
            {t('tabs.reopenClosed')}
          </MenuItem>
        </MenuSection>
        <MenuSeparator />
        <MenuSection>
          {project !== null && (
            <MenuItem
              id="thisComputer"
              icon={<Laptop />}
              aria-label={t('codex.chat.newTabOnThisComputer', {
                name: providerName(tabs.usualAtHome),
              })}
              onAction={tabs.openThisComputer}
            >
              {t('tabs.onThisComputer')}
            </MenuItem>
          )}
          <MenuItem
            id="choose"
            icon={<FolderOpen />}
            onAction={() => void tabs.chooseFolder('claude')}
          >
            {t('tabs.chooseFolder')}
          </MenuItem>
          {inWorktrees.length > 0 && (
            <MenuItem
              id="worktrees"
              icon={<GitBranch />}
              textValue={t('tabs.worktrees')}
              onAction={tabs.showWorktrees}
            >
              <NewTabLabel tabs={tabs} folder={elsewhere}>
                {t('tabs.worktrees')}
              </NewTabLabel>
            </MenuItem>
          )}
        </MenuSection>
        {recent.length > 0 && (
          <>
            <MenuSeparator />
            <MenuSection title={t('tabs.recentFolders')}>
              {recent.map((path) => (
                <MenuItem
                  key={path}
                  id={`recent:${path}`}
                  textValue={baseName(path)}
                  detail={tildePath(parentPath(path))}
                  onAction={() => tabs.openIn('claude', path)}
                >
                  {baseName(path)}
                </MenuItem>
              ))}
            </MenuSection>
          </>
        )}
      </Menu>
    </MenuTrigger>
  );
}
