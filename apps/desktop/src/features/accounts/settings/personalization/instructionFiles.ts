import type { Provider } from '@/ipc/types';

interface InstructionFile {
  /** Where it is in the home folder of the account's Linux. */
  place: string;
  read: 'instructions.get' | 'codex.instructions';
  save: 'instructions.set' | 'codex.saveInstructions';
  /** What to know of the projects' own files. */
  note: 'accountSettings.personalization.codex.inProjects' | null;
}

/** What Claude Code and Codex are told in all conversations of an account. */
export const INSTRUCTION_FILES: Record<Provider, InstructionFile> = {
  claude: {
    place: '/.claude/CLAUDE.md',
    read: 'instructions.get',
    save: 'instructions.set',
    note: null,
  },
  codex: {
    place: '/.codex/AGENTS.md',
    read: 'codex.instructions',
    save: 'codex.saveInstructions',
    note: 'accountSettings.personalization.codex.inProjects',
  },
};
