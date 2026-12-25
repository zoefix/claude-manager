import { commandOf } from '@/features/accounts/accountStatus';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import type { Methods } from '../methods';
import type {
  ClaudeInstructions,
  InstanceId,
  InstanceTarget,
  Provider,
  SetClaudeInstructions,
} from '../types';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';

type Handlers = {
  [M in
    | 'instructions.get'
    | 'instructions.set'
    | 'codex.instructions'
    | 'codex.saveInstructions']: (params: Methods[M]['params']) => Methods[M]['result'];
};

const MAX_BYTES = 256 * 1024;
const USERS = ['mark', 'george', 'luke', 'olivia', 'henry', 'grace'];

const SAMPLE = `# 個人指示

- 一律使用台灣繁體中文回覆。
- 程式碼註解使用英文，盡量精簡。
- 修改前先說明計畫，完成後列出驗證結果。
`;

interface Stored {
  content: string;
  revision: string;
}

/** What each account's Claude Code and Codex are told, as the daemon reads and saves it. */
export function instructionHandlers(runtime: MockRuntime): Handlers {
  const claude = fileOf(runtime, 'claude', '.claude/CLAUDE.md', [
    [ids.personal, { content: SAMPLE, revision: crypto.randomUUID() }],
  ]);
  const codex = fileOf(runtime, 'codex', '.codex/AGENTS.md');
  return {
    'instructions.get': claude.read,
    'instructions.set': claude.save,
    'codex.instructions': codex.read,
    'codex.saveInstructions': codex.save,
  };
}

/** One such file in every account's home folder, readable only while the account's Linux runs. */
function fileOf(
  runtime: MockRuntime,
  of: Provider,
  place: string,
  stored: [InstanceId, Stored][] = [],
) {
  const files = new Map(stored);

  const running = (reference: string) => {
    const entry = runtime.findInstance(reference);
    if (!providersOf(entry.instance).includes(of)) {
      const provider = providerName(of);
      runtime.fail('provider_missing', `the account does not have ${provider}`, { provider });
    }
    if (entry.status.state.kind !== 'running') {
      runtime.fail('instance_not_running', 'The sandbox is not running', {
        account: commandOf(entry),
      });
    }
    const user = USERS[(entry.instance.slot - 1) % USERS.length];
    return { id: entry.instance.id, path: `/home/${user}/${place}` };
  };

  const view = (path: string, file: Stored | undefined): ClaudeInstructions => ({
    path,
    content: file?.content ?? '',
    revision: file?.revision ?? null,
    maxBytes: MAX_BYTES,
  });

  return {
    read: ({ instance }: InstanceTarget) => {
      const { id, path } = running(instance);
      return view(path, files.get(id));
    },
    save: ({ instance, content, revision }: SetClaudeInstructions) => {
      const { id, path } = running(instance);
      if (new TextEncoder().encode(content).length > MAX_BYTES) {
        runtime.fail('instructions_too_large', `${path} is too large`, { path, limit: '256 KB' });
      }
      const current = files.get(id);
      if ((current?.revision ?? null) !== revision) {
        runtime.fail('instructions_changed', `${path} changed after it was read`, { path });
      }
      const next =
        current && current.content === content
          ? current
          : { content, revision: crypto.randomUUID() };
      files.set(id, next);
      return view(path, next);
    },
  };
}
