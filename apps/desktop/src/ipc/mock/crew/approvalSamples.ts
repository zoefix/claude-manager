// `showOps()`'s fewer approvals: a command whose script changed since it was approved, and the
// rules of 登入頁改版, in force and proposed, with what they let through.
import type { CrewQuestion, CrewRule } from '../../types';
import { keepApproved, keepHit, keepScript } from './approvals';
import { FOLDER, goalIds } from './samples';
import type { CrewState } from './state';

const PATH = 'scripts/check-sign-in.sh';
const SHA_NOW = 'c3f1e0a29b7d4e6f8a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f6071';
const SHA_BEFORE = '5b9e2d7c1a0f3e4d5c6b7a8f9e0d1c2b3a4f5e6d7c8b9a0f1e2d3c4b5a6f7e8d';

const BEFORE = [
  '#!/usr/bin/env bash',
  '# Checks the sign-in page before a preview deploy.',
  'set -euo pipefail',
  '',
  'pnpm --filter desktop typecheck',
  'pnpm --filter desktop vitest run src/features/auth',
  'pnpm --filter desktop test:e2e -- --grep sign-in',
  'echo "sign-in checks passed"',
];

const NOW = [
  '#!/usr/bin/env bash',
  '# Checks the sign-in page before a preview deploy.',
  'set -euo pipefail',
  '',
  'quick=false',
  'case "$*" in *--quick*) quick=true ;; esac',
  '',
  'pnpm --filter desktop typecheck',
  'pnpm --filter desktop vitest run src/features/auth',
  'if [[ "$quick" == false ]]; then',
  '  pnpm --filter desktop test:e2e -- --grep sign-in',
  'fi',
  'curl -fsS "$PREVIEW_URL/healthz" > /dev/null',
  'echo "sign-in checks passed"',
];

/** From `BEFORE` to `NOW`, as the daemon writes it. */
const DIFF = [
  '@@ -2,7 +2,13 @@',
  ` ${BEFORE[1]}`,
  ` ${BEFORE[2]}`,
  ' ',
  `+${NOW[4]}`,
  `+${NOW[5]}`,
  '+',
  ` ${BEFORE[4]}`,
  ` ${BEFORE[5]}`,
  `-${BEFORE[6]}`,
  `+${NOW[9]}`,
  `+${NOW[10]}`,
  `+${NOW[11]}`,
  `+${NOW[12]}`,
  ` ${BEFORE[7]}`,
].join('\n');

const textOf = (lines: readonly string[]) => `${lines.join('\n')}\n`;

/** The question of a member that asks to run the script. */
export function scriptQuestion(at: string): CrewQuestion {
  return {
    id: 'q3',
    kind: 'command',
    command: `bash ${PATH} --quick`,
    text: '部署預覽前先跑一次登入頁的檢查。',
    summary: '跑型別檢查與登入頁的單元測試，再確認預覽站台活著；不改任何檔案。',
    to: 'you',
    at,
    script: {
      path: PATH,
      sha256: SHA_NOW,
      bytes: new TextEncoder().encode(textOf(NOW)).length,
      change: 'changed',
    },
  };
}

export function showApprovals(crew: CrewState, at: (minutesAgo: number) => string): void {
  keepScript(crew, SHA_NOW, textOf(NOW));
  keepScript(crew, SHA_BEFORE, textOf(BEFORE));
  keepApproved(crew, goalIds.signIn, PATH, { sha256: SHA_BEFORE, at: at(26 * 60), diff: DIFF });

  const goal = crew.goal(goalIds.signIn);
  const rules: CrewRule[] = [
    {
      id: 'r1a2b3c4d5e6f',
      goal: goal.id,
      kind: 'prefix',
      value: 'pnpm --filter desktop vitest run',
      reason: '成員常跑單元測試，只讀檔案、不改東西。',
      state: 'active',
      proposedAt: at(3 * 60),
      decidedAt: at(3 * 60 - 4),
      hits: 3,
      hitAt: at(6),
    },
    {
      id: 'r2b3c4d5e6f70',
      goal: goal.id,
      kind: 'read',
      value: `${FOLDER}/design`,
      reason: '前端要對照設計稿，只會讀，不會改。',
      state: 'proposed',
      proposedAt: at(4),
    },
  ];
  goal.rules = rules;
  for (const [task, command, minutes] of [
    ['t00002', 'pnpm --filter desktop vitest run src/features/auth', 52],
    ['t00003', 'pnpm --filter desktop vitest run src/auth/limit.test.ts', 31],
    ['t00002', 'pnpm --filter desktop vitest run src/features/auth/SignIn.test.tsx', 6],
  ] as const) {
    keepHit(crew, goal.id, { rule: 'r1a2b3c4d5e6f', task, command, at: at(minutes) });
  }
}
