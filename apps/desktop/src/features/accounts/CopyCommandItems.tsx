import { Copy } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { InstanceView } from '@/ipc/types';
import { MenuItem } from '@/ui/Menu';
import { commandsOf } from './accountCommands';

/** 「複製指令」 of an account's menus, one for each agent's command where it has several. */
export function CopyCommandItems({
  view,
  onCopy,
}: {
  view: InstanceView;
  onCopy: (command: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  const commands = commandsOf(view);
  return commands.map(({ provider, command }) => (
    <MenuItem
      key={provider}
      id={`copy-${provider}`}
      icon={<Copy />}
      onAction={() => void onCopy(command)}
    >
      {commands.length > 1 ? t('account.copyNamedCommand', { command }) : t('account.copyCommand')}
    </MenuItem>
  ));
}
