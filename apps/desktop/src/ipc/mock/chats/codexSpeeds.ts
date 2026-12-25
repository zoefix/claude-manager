// The speeds of a conversation with Codex in the preview. One picked is what the next message goes
// at, whatever its turn is doing, and stays so for the models after it.
import type { DesktopModes, ModelTier } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import { MOCK_CODEX_MODELS } from '../codex/models';
import type { TabChat } from './tabChat';

/** Asks for a model's standard speed (`STANDARD_TIER` of the protocol). */
const STANDARD = 'default';

type Speeds = Pick<DesktopModes, 'tiers' | 'tier' | 'isSwitchingTier'>;

function tiersOf(model: string | undefined): readonly ModelTier[] {
  return MOCK_CODEX_MODELS.find(({ id }) => id === model)?.tiers ?? [];
}

const nextTiers = ({ controls }: TabChat) => tiersOf(controls.switching?.model ?? controls.model);

/** What the frame says of them; a model without the one that was picked goes at its standard. */
export function speedsOf(tab: TabChat): Speeds {
  const { turn, controls, settings } = tab;
  const among = (tiers: readonly ModelTier[], tier: string | null | undefined) =>
    tiers.find(({ id }) => id === tier)?.id;
  const tiers = nextTiers(tab);
  const tier = among(tiers, settings.tier);
  const isSwitchingTier = turn !== null && among(tiersOf(controls.model), turn.tier) !== tier;
  return {
    ...(tiers.length > 0 ? { tiers: [...tiers] } : {}),
    ...(tier ? { tier } : {}),
    ...(isSwitchingTier ? { isSwitchingTier } : {}),
  };
}

export function setTier(tab: TabChat, tier: string): void {
  if (tier !== STANDARD && !nextTiers(tab).some(({ id }) => id === tier)) {
    throw new DaemonError(
      apiError('invalid_request', 'the session does not offer that', { reason: 'notOffered' }),
    );
  }
  tab.settings.tier = tier === STANDARD ? null : tier;
}
