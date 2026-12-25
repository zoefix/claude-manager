import { ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import { SubmenuTrigger } from 'react-aria-components';
import { ProviderIcon } from '@/features/claudeChat/ProviderIcon';
import { Menu, MenuItem } from '@/ui/Menu';
import type { BulkItem } from './useBulkMenu';

export interface BulkMenuItemProps {
  id: string;
  icon: ReactNode;
  item: BulkItem;
  isDisabled: boolean;
}

/**
 * Opening or closing all of a folder's conversations: at once, or with whose behind the row where
 * they are with more than one agent.
 */
export function BulkMenuItem({ id, icon, item, isDisabled }: BulkMenuItemProps) {
  const { name, figure, label, reason, choices } = item;
  if (isDisabled || !choices) {
    return (
      <MenuItem
        id={id}
        icon={icon}
        isDisabled={isDisabled}
        textValue={name}
        aria-label={isDisabled ? undefined : label}
        trailing={isDisabled ? undefined : figure}
        detail={isDisabled ? reason : undefined}
        onAction={item.run}
      >
        {name}
      </MenuItem>
    );
  }
  return (
    <SubmenuTrigger>
      <MenuItem
        id={id}
        icon={icon}
        textValue={name}
        aria-label={label}
        trailing={
          <>
            {figure}
            <ChevronRight size={14} aria-hidden="true" />
          </>
        }
      >
        {name}
      </MenuItem>
      <Menu placement="end top" aria-label={name}>
        {choices.map(({ provider, run, ...choice }) => (
          <MenuItem
            key={provider ?? 'all'}
            id={provider ?? 'all'}
            icon={provider ? <ProviderIcon provider={provider} isTinted /> : icon}
            textValue={choice.name}
            aria-label={choice.label}
            trailing={choice.figure}
            onAction={run}
          >
            {choice.name}
          </MenuItem>
        ))}
      </Menu>
    </SubmenuTrigger>
  );
}
