// `/compact` and `/review` in a conversation with Codex of the preview: what a message has it do
// instead of being said, and what a review goes through.
import { isAgentCommand, namesSkill } from '@/features/claudeChat/slash/agentCommand';
import { ran } from './codexCards';
import type { Step } from './codexSteps';
import { CODEX_COMMANDS } from './desktopFrame';
import type { Turn } from './tabChat';

type Order = NonNullable<Turn['order']>;

/** A command alone; with images it is words like any other. */
export function orderIn(text: string, images: number): Order | null {
  if (images > 0 || !isAgentCommand('codex', text)) return null;
  return text.trim() === '/compact' ? 'compact' : 'review';
}

/** Whether only a turn of its own does it: a turn that runs takes neither a command nor a skill. */
export function needsOwnTurn(text: string, images: number): boolean {
  return orderIn(text, images) !== null || namesSkill(CODEX_COMMANDS, text);
}

const FOUND = `看完了還沒提交的變更，有兩個地方要先處理：

1. **[P1] 更新 token 失敗時會一直重試** — \`src/auth.rs:42\`
   \`refresh_token\` 出錯就再叫自己一次，伺服器拒絕的時候不會停。先分清楚「被拒絕」和「連不上」，只有後者再試。
2. **[P2] 測試沒有蓋到快到期的情況** — \`tests/auth.rs:18\`
   現在只測已經過期的 token；差 30 秒到期的也會走新的那條路。

其他變更看起來沒有問題。`;

export function reviewSteps(): Step[] {
  return [
    { kind: 'think', text: '先看有哪些變更，再一個檔案一個檔案讀。' },
    { kind: 'run', call: ran('git diff --stat', ' src/auth.rs    | 18 +++++++++++-------\n') },
    { kind: 'run', call: ran('git diff src/auth.rs', '@@ -38,7 +38,11 @@ impl Session {\n') },
    { kind: 'say', text: FOUND },
  ];
}
