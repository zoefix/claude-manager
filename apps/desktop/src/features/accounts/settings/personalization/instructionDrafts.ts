import { create } from 'zustand';
import type { ClaudeInstructions, InstanceId, Provider } from '@/ipc/types';

/** Unsaved edits to one of an account's files, and the version of it they started from. */
export interface InstructionDraft {
  base: ClaudeInstructions;
  text: string;
}

interface DraftStore {
  /** By `draftKey`. */
  drafts: Partial<Record<string, InstructionDraft>>;
  set: (key: string, draft: InstructionDraft | null) => void;
}

/** An account has a file for Claude Code and one for Codex, each with edits of its own. */
export function draftKey(instance: InstanceId, of: Provider): string {
  return `${instance}/${of}`;
}

/**
 * Kept in memory for as long as the app runs, so switching sections or closing the settings
 * sheet never throws an edit away. Never written to disk: the file lives in Linux.
 */
export const useInstructionDrafts = create<DraftStore>((set) => ({
  drafts: {},
  set: (key, draft) =>
    set(({ drafts }) => {
      const next = { ...drafts };
      if (draft) next[key] = draft;
      else delete next[key];
      return { drafts: next };
    }),
}));

/** The text a textarea holds for this content: line breaks as `\n`, as browsers keep them. */
export function editable(content: string): string {
  return content.replace(/\r\n?/g, '\n');
}
