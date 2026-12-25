import { Menu, MenuSection, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import {
  ChatMenuHeader,
  ChatMenuItem,
  ChatMenuSeparator,
  ChatPopover,
  menuClass,
  type RowState,
} from '../kit/ChatMenu';
import { effortName } from '../modelCatalog';

export const EFFORT_ROW = ':effort';
/** No effort is called so: the switch beside them is told apart. */
const ULTRACODE_ROW = ':ultracode';

/** The efforts the model takes, and Ultracode under them where there is one. */
export function EffortMenu({
  header,
  efforts,
  current,
  usual = null,
  state,
  hasUltracode,
  isUltracode,
  isRunning,
  onPick,
  onToggleUltracode,
}: {
  header: string;
  efforts: readonly string[];
  current: string | null;
  /** The one the model goes at where nobody chose; null where its agent does not say. */
  usual?: string | null;
  state: RowState;
  hasUltracode: boolean;
  isUltracode: boolean;
  isRunning: boolean;
  onPick: (level: string) => void;
  onToggleUltracode: () => void;
}) {
  const { t } = useTranslation();
  return (
    <SubmenuTrigger>
      <ChatMenuItem
        id={EFFORT_ROW}
        label={t('chat.effort.label')}
        current={current ? effortName(current, t) : undefined}
      />
      <ChatPopover offset={6} width={200}>
        <Menu
          aria-label={t('chat.effort.label')}
          className={menuClass}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={current ? [current] : []}
          onAction={(key) => {
            if (key === ULTRACODE_ROW) onToggleUltracode();
            else onPick(String(key));
          }}
        >
          {efforts.length > 0 && (
            <MenuSection aria-label={header}>
              <ChatMenuHeader>{header}</ChatMenuHeader>
              {efforts.map((level) => (
                <ChatMenuItem
                  key={level}
                  id={level}
                  label={effortName(level, t)}
                  current={level === usual ? t('codex.chat.effort.usual') : undefined}
                  {...state}
                />
              ))}
            </MenuSection>
          )}
          {hasUltracode && efforts.length > 0 && <ChatMenuSeparator />}
          {hasUltracode && (
            <MenuSection
              aria-label={t('chat.effort.ultracode')}
              selectionMode="multiple"
              selectedKeys={isUltracode ? [ULTRACODE_ROW] : []}
            >
              <ChatMenuItem
                id={ULTRACODE_ROW}
                label={t('chat.effort.ultracode')}
                isAccent
                isDisabled={isRunning}
                hint={isRunning ? t('chat.effort.ultracodeBusy') : undefined}
              />
            </MenuSection>
          )}
        </Menu>
      </ChatPopover>
    </SubmenuTrigger>
  );
}
