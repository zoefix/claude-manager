// The controls of a conversation with Codex in the preview: its modes, and the models and efforts
// its account's Codex offers.
import { fittingEffort } from '@/features/claudeChat/modelCatalog';
import type { ChatControls, PermissionModeId, StartChat } from '@/gen/proto';
import { MOCK_CODEX_MODELS } from '../codex/models';

/** It has none that judges by itself what to ask about. */
export const CODEX_MODES: readonly PermissionModeId[] = [
  'default',
  'acceptEdits',
  'plan',
  'bypass',
];
const FIRST_EFFORT = 'medium';

type ModelControls = Pick<ChatControls, 'models' | 'model' | 'efforts' | 'effort'>;

export function isCodexModel(model: string): boolean {
  return MOCK_CODEX_MODELS.some(({ id }) => id === model);
}

/** What it runs on once `model` is picked, at `effort` or the nearest one the model takes. */
export function codexModelControls(model?: string, effort = FIRST_EFFORT): ModelControls {
  const row = MOCK_CODEX_MODELS.find(({ id }) => id === model) ?? MOCK_CODEX_MODELS[0];
  const runs = model ?? row?.id;
  const efforts = [...(row?.efforts ?? [])];
  return {
    models: [...MOCK_CODEX_MODELS],
    ...(runs ? { model: runs } : {}),
    efforts,
    effort: fittingEffort(effort, efforts) ?? effort,
  };
}

/** The controls it starts with, as its start asked for them. */
export function codexControls({
  mode,
  model,
  effort,
}: Pick<StartChat, 'mode' | 'model' | 'effort'>): ChatControls {
  return {
    mode: mode ?? 'default',
    modes: [...CODEX_MODES],
    ...codexModelControls(model, effort),
    ...(model ? { pickedModel: model } : {}),
  };
}
