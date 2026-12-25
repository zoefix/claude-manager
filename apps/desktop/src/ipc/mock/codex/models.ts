import type { ModelChoice } from '@/gen/proto';

/** What the accounts' Codex offers in the preview, its own pick first. Made up. */
export const MOCK_CODEX_MODELS: readonly ModelChoice[] = [
  {
    id: 'gpt-mock-codex',
    label: 'GPT Mock Codex',
    description: 'For everyday coding.',
    efforts: ['low', 'medium', 'high', 'xhigh'],
    defaultEffort: 'medium',
    tiers: [
      { id: 'priority', label: 'Fast', description: '1.5x speed, increased usage' },
      { id: 'flex', label: 'Flex', description: 'Slower, for work that can wait' },
    ],
  },
  {
    id: 'gpt-mock-codex-mini',
    label: 'GPT Mock Codex mini',
    description: 'Faster, for small changes.',
    efforts: ['low', 'medium', 'high'],
    defaultEffort: 'medium',
  },
];
