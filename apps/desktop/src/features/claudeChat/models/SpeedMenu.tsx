import { Menu, MenuSection, SubmenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { STANDARD_TIER, usesMore } from '@/features/crew/lineup/model/tiers';
import type { ModelTier } from '@/gen/proto';
import { ChatMenuHeader, ChatMenuItem, ChatPopover, menuClass } from '../kit/ChatMenu';

export const SPEED_ROW = ':speed';

/** The speeds the model has beside its standard one, by the names its agent gives them. */
export function SpeedMenu({
  header,
  tiers,
  current,
  onPick,
}: {
  header: string;
  tiers: readonly ModelTier[];
  /** Null for the standard speed. */
  current: string | null;
  onPick: (tier: string) => void;
}) {
  const { t } = useTranslation();
  const standard = t('crewLineup.speed.standard');
  /** That it costs more is said in the person's language, and the agent's own words on hover. */
  const aboutOf = ({ description }: ModelTier) => {
    if (!description) return {};
    return usesMore(description)
      ? { description: t('crewLineup.speed.usesMore'), hint: description }
      : { description };
  };
  return (
    <SubmenuTrigger>
      <ChatMenuItem
        id={SPEED_ROW}
        label={t('crewLineup.editor.tier')}
        current={tiers.find(({ id }) => id === current)?.label ?? standard}
      />
      <ChatPopover offset={6} width={220}>
        <Menu
          aria-label={t('crewLineup.editor.tier')}
          className={menuClass}
          selectionMode="single"
          disallowEmptySelection
          selectedKeys={[current ?? STANDARD_TIER]}
          onAction={(key) => onPick(String(key))}
        >
          <MenuSection aria-label={header}>
            <ChatMenuHeader>{header}</ChatMenuHeader>
            <ChatMenuItem id={STANDARD_TIER} label={standard} />
            {tiers.map((tier) => (
              <ChatMenuItem key={tier.id} id={tier.id} label={tier.label} {...aboutOf(tier)} />
            ))}
          </MenuSection>
        </Menu>
      </ChatPopover>
    </SubmenuTrigger>
  );
}
