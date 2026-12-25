import { Menu, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import {
  ChatMenuItem,
  ChatMenuSeparator,
  ChatPopover,
  menuClass,
  type RowState,
} from '../kit/ChatMenu';
import type { ModelChoice } from '../modelCatalog';

// No model is called so: what stands beside them in a menu is told apart.
export const MORE_ROW = ':more-models';
const ID_ROW = ':model-id';

/** 「更多模型」: the earlier models, and any other by its id where one may be given. */
export function MoreModels({
  rows,
  current,
  stateOf,
  canNameId,
  onPick,
  onNameId,
}: {
  rows: readonly ModelChoice[];
  /** The model in use, when the menu itself has no row of it; it may be in no list. */
  current: ModelChoice | null;
  /** Null for a model given by its id. */
  stateOf: (row: ModelChoice | null) => RowState;
  canNameId: boolean;
  onPick: (value: string) => void;
  onNameId: () => void;
}) {
  const { t } = useTranslation();
  const isListed = current === null || rows.some((row) => row.value === current.value);
  const shown = isListed ? rows : [current, ...rows];
  if (shown.length === 0 && !canNameId) return null;
  return (
    <SubmenuTrigger>
      <ChatMenuItem id={MORE_ROW} label={t('chat.model.more')} current={current?.name} />
      <ChatPopover offset={6} width={200}>
        <Menu
          aria-label={t('chat.model.more')}
          className={menuClass}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={current ? [current.value] : []}
          onAction={(key) => {
            if (key === ID_ROW) onNameId();
            else onPick(String(key));
          }}
        >
          {shown.map((row) => (
            <ChatMenuItem key={row.value} id={row.value} label={row.name} {...stateOf(row)} />
          ))}
          {canNameId && shown.length > 0 && <ChatMenuSeparator />}
          {canNameId && (
            <ChatMenuItem id={ID_ROW} label={t('chat.model.byId')} {...stateOf(null)} />
          )}
        </Menu>
      </ChatPopover>
    </SubmenuTrigger>
  );
}
