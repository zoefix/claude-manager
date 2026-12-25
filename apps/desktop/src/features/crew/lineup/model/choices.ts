// What a card's editor may offer for its model, effort and speed. An account takes what its Claude
// Code offers, or any other model by its id; so does an agent CLI from the catalog that takes a
// model, whether or not it lists any. An account's Codex and any other agent take what they said
// they offer, and one that offers nothing, cannot be asked, or is gone gets none.
import {
  type ModelChoice as ModelRow,
  modelLabel,
  NO_ROWS,
  offeredEfforts,
  rowOf,
} from '@/features/claudeChat/modelCatalog';
import { canDo } from '@/features/claudeChat/provider';
import type {
  AgentCli,
  AgentModel,
  AgentOptions,
  AgentTier,
  CrewMember,
  HostAgent,
  Provider,
  TeamMemberRef,
} from '@/ipc/types';
import { providerOfWorker } from '../../model/workers';
import type { MemberPatch } from '../edits/memberPatch';
import { STANDARD_TIER } from './tiers';

export interface ModelChoice extends ModelRow {
  /** The efforts it takes, lowest first; empty when it takes none. */
  efforts: readonly string[];
  /** The speeds it lists besides the standard one; only Codex's models list any. */
  tiers: readonly AgentTier[];
}

export interface Choices {
  /** An account's earlier models come last. */
  models: readonly ModelChoice[];
  /** The model in use when none is set, when known. */
  fallback: ModelChoice | null;
  /** The efforts to choose from while which model is in use, or what it takes, is not known. */
  usualEfforts: readonly string[];
  /** Whether a model the list does not have may be given by its id. */
  takesAnyModel: boolean;
  /** An id is the CLI's own word: it goes by itself, not by the Claude model it may name. */
  isById: boolean;
  /** An effort is taken only with a model, and who does it has none of its own. */
  needsModel: boolean;
  state: 'ready' | 'loading' | 'unreadable';
}

/** What an account's Claude Code or Codex offers (`useAccountModels`), as far as it is known. */
export interface AccountModels {
  rows: readonly ModelRow[];
  /** The full name of the model it picks when a card names none. */
  defaultModel?: string | undefined;
  isPending: boolean;
}

const NONE: Choices = {
  models: [],
  fallback: null,
  usualEfforts: [],
  takesAnyModel: false,
  isById: false,
  needsModel: false,
  state: 'ready',
};
const UNKNOWN: AccountModels = { rows: NO_ROWS, isPending: false };

function accountChoices(
  { rows, defaultModel, isPending }: AccountModels,
  provider: Provider,
): Choices {
  const takesAnyModel = canDo(provider, 'modelById');
  // One that takes nothing but what it lists has no efforts either before it did.
  const usualEfforts = takesAnyModel || rows.length > 0 ? offeredEfforts(rows) : [];
  const models = rows.map((row) => ({ ...row, efforts: row.efforts ?? usualEfforts, tiers: [] }));
  return {
    models,
    fallback: rowOf(defaultModel, models) ?? null,
    usualEfforts,
    takesAnyModel,
    isById: false,
    needsModel: false,
    state: isPending ? 'loading' : 'ready',
  };
}

interface Options {
  data?: AgentOptions;
  isPending: boolean;
}

interface Listed {
  state: Choices['state'];
  /** None unless `ready`. */
  models: readonly AgentModel[];
}

const NO_LIST: Listed = { state: 'ready', models: [] };

function listedBy({ data, isPending }: Options): Listed {
  if (!data) return { state: isPending ? 'loading' : 'unreadable', models: [] };
  return data.problem
    ? { state: 'unreadable', models: [] }
    : { state: 'ready', models: data.models };
}

const choiceOf = ({ id, label, efforts }: AgentModel): ModelChoice => ({
  value: id,
  name: label,
  efforts,
  tiers: [],
});

/** The catalog says what it takes at once; only its list, where it has one, is waited for. */
function cliChoices(agent: HostAgent, cli: AgentCli, options: Options): Choices {
  const { state, models } = cli.listsModels ? listedBy(options) : NO_LIST;
  const rows = models.map(choiceOf);
  const inUse = agent.model ?? models.find((model) => model.isDefault)?.id;
  return {
    models: rows,
    fallback: rows.find((row) => row.value === inUse) ?? null,
    usualEfforts: cli.efforts ?? [],
    takesAnyModel: cli.takesModel ?? false,
    isById: true,
    needsModel: cli.effortNeedsModel === true && agent.model === undefined,
    state,
  };
}

export function choicesOf(
  worker: TeamMemberRef,
  agent: HostAgent | undefined,
  options: Options,
  account: AccountModels = UNKNOWN,
): Choices {
  const provider = providerOfWorker(worker);
  if (provider) return accountChoices(account, provider);
  if (!agent) return NONE;
  if (agent.kind === 'cli' && agent.cli) return cliChoices(agent, agent.cli, options);
  const { state, models: listed } = listedBy(options);
  if (state !== 'ready') return { ...NONE, state };
  const models = listed.map((model) => ({
    ...choiceOf(model),
    tiers: agent.kind === 'codex' ? (model.tiers ?? []) : [],
  }));
  const isDefault = listed.findIndex((model) => model.isDefault);
  const fallback = models.find((model) => model.value === agent.model) ?? models[isDefault] ?? null;
  return {
    ...NONE,
    models,
    fallback,
    usualEfforts: (fallback ?? models[0])?.efforts ?? [],
  };
}

function rowFor({ models, isById }: Choices, model: string): ModelChoice | undefined {
  return isById ? models.find((row) => row.value === model) : rowOf(model, models);
}

/** The model in use once `model` (or the default) is chosen, when it is known. */
function inUse(choices: Choices, model: string | undefined): ModelChoice | undefined {
  return (model === undefined ? choices.fallback : rowFor(choices, model)) ?? undefined;
}

/** The efforts on offer once `model` (or the default) is the model in use. */
export function effortsFor(choices: Choices, model: string | undefined): readonly string[] {
  if (model === undefined && choices.needsModel) return [];
  return inUse(choices, model)?.efforts ?? choices.usualEfforts;
}

/** The speeds the model in use lists; none when which model that is is not known. */
export function tiersFor(choices: Choices, model: string | undefined): readonly AgentTier[] {
  return inUse(choices, model)?.tiers ?? [];
}

/** Whether a speed chosen still stands once `model` is the model in use. */
export function keepsTier(
  choices: Choices,
  model: string | undefined,
  tier: string | undefined,
): boolean {
  if (tier === undefined) return true;
  const tiers = tiersFor(choices, model);
  return tiers.length > 0 && (tier === STANDARD_TIER || tiers.some((each) => each.id === tier));
}

/** What choosing `model` changes: an effort or a speed it does not take goes with the old one. */
export function patchForModel(
  choices: Choices,
  { effort, tier }: Pick<CrewMember, 'effort' | 'tier'>,
  model: string | undefined,
): MemberPatch {
  const keepsEffort = effort === undefined || effortsFor(choices, model).includes(effort);
  return {
    model,
    ...(keepsEffort ? {} : { effort: undefined }),
    ...(keepsTier(choices, model, tier) ? {} : { tier: undefined }),
  };
}

export function modelName(choices: Choices, model: string): string {
  if (choices.isById) return rowFor(choices, model)?.name ?? model;
  return modelLabel(model, choices.models);
}
