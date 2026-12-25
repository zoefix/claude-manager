import { Check, ChevronDown, type LucideIcon } from 'lucide-react';
import {
  Button,
  Header,
  Menu,
  MenuItem,
  MenuSection,
  MenuTrigger,
  Text,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ENGINE_GLYPHS, ENGINES, useEngineText } from '@/features/buildPlace/engines';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceMutation } from '@/ipc/mutations';
import { useInstanceBySlot } from '@/ipc/queries';
import type { BuildPlace } from '@/ipc/types';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import rows from './BuildPlacePicker.module.css';
import { ChatPopover, menuClass } from './kit/ChatMenu';
import menuStyles from './kit/ChatMenu.module.css';
import { ChatTooltip } from './kit/ChatTooltip';
import { ICON_SM, ICON_XS } from './kit/icons';
import styles from './PromptFooter.module.css';
import { canDo } from './provider';
import { useTabProvider } from './tabProvider';

/**
 * The account's 任務引擎 under the chat box (engines.ts). One choice for the whole account, so
 * every conversation and terminal of it that goes by it shows the same.
 */
export function BuildPlacePicker({
  tabId,
  isOpen,
  onOpenChange,
  isFolded = false,
}: {
  tabId: string;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
  /** Only its mark shows: the tooltip says the word. */
  isFolded?: boolean;
}) {
  const { t } = useTranslation();
  const text = useEngineText();
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const view = useInstanceBySlot(slot ?? 0);
  const goesByIt = canDo(useTabProvider(tabId), 'buildPlace');
  const update = useInstanceMutation('instance.update', {
    onError: () => showToast({ title: t('chat.build.failed'), tone: 'warn' }),
  });
  if (!view || !goesByIt) return null;

  const place = update.isPending
    ? (update.variables?.patch.buildPlace ?? view.instance.buildPlace)
    : view.instance.buildPlace;
  const Glyph = ENGINE_GLYPHS[place];
  const label = t('chat.build.label');

  const pick = (target: BuildPlace) => {
    if (target === view.instance.buildPlace) return;
    update.mutate(
      { id: view.instance.id, patch: { buildPlace: target } },
      {
        onSuccess: () => announce(text.changed(target)),
      },
    );
  };

  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      <ChatTooltip
        content={isFolded ? `${label} · ${text.name(place)}` : label}
        isDisabled={isOpen}
      >
        <Button className={styles.control} data-kind="build" aria-label={text.name(place)}>
          <Glyph {...ICON_SM} className={styles.glyph} />
          <span className={styles.buildLabel}>{text.name(place)}</span>
          <ChevronDown {...ICON_XS} className={styles.chevron} />
        </Button>
      </ChatTooltip>
      <ChatPopover placement="top start" offset={4} maxWidth={400}>
        <Menu
          aria-label={label}
          className={`${menuClass} ${rows.menu}`}
          onAction={(key) => pick(String(key) as BuildPlace)}
        >
          <MenuSection selectionMode="single" disallowEmptySelection selectedKeys={[place]}>
            <Header className={menuStyles.header}>{t('chat.build.header')}</Header>
            {ENGINES.map((item) => (
              <EngineItem
                key={item}
                id={item}
                glyph={ENGINE_GLYPHS[item]}
                label={text.name(item)}
                tag={text.tag(item)}
                about={text.about(item)}
              />
            ))}
          </MenuSection>
        </Menu>
      </ChatPopover>
    </MenuTrigger>
  );
}

/** One engine: its tile, its name and the capsule that says how fast it is. */
function EngineItem({
  id,
  glyph: ItemGlyph,
  label,
  tag,
  about,
}: {
  id: BuildPlace;
  glyph: LucideIcon;
  label: string;
  tag: string;
  about: string;
}) {
  return (
    <MenuItem id={id} textValue={label} aria-label={label} className={rows.item} data-place={id}>
      {({ isSelected }) => (
        <>
          <span className={rows.tile} aria-hidden="true">
            <ItemGlyph {...ICON_SM} />
          </span>
          <span className={rows.name}>{label}</span>
          <span className={rows.tag} aria-hidden="true">
            {tag}
          </span>
          {/* The row shows no explanation; assistive tech still reads one. */}
          <Text slot="description" className="visually-hidden">
            {about}
          </Text>
          <Check
            {...ICON_SM}
            className={rows.check}
            data-on={isSelected || undefined}
            aria-hidden="true"
          />
        </>
      )}
    </MenuItem>
  );
}
