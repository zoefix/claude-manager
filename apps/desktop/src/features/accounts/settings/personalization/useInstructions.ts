import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useMemo } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ClaudeInstructions, InstanceId, Provider } from '@/ipc/types';
import { draftKey, editable, useInstructionDrafts } from './instructionDrafts';
import { INSTRUCTION_FILES } from './instructionFiles';

const encoder = new TextEncoder();

/**
 * An account's `~/.claude/CLAUDE.md` or `~/.codex/AGENTS.md`, read from its Linux while it runs,
 * with the person's unsaved edits on top. A save names the version the edits started from; when
 * the file changed in Linux meanwhile, `isOutdated` asks the person what to keep.
 */
export function useInstructions(instance: InstanceId, of: Provider, isRunning: boolean) {
  const client = useDaemon();
  const queries = useQueryClient();
  const { place, read, save: saveMethod } = INSTRUCTION_FILES[of];
  const key = queryKeys.instructions(instance, of);
  const edited = draftKey(instance, of);
  const draft = useInstructionDrafts((store) => store.drafts[edited]);
  const setDraft = useInstructionDrafts((store) => store.set);

  const file = useQuery({
    queryKey: key,
    queryFn: async () => {
      const found = await client.call(read, { instance });
      if (typeof found.content !== 'string' || !found.path.endsWith(place)) {
        throw new Error(`Unexpected answer to ${read}`);
      }
      return found;
    },
    enabled: isRunning,
    staleTime: 0,
    retry: false,
  });
  const latest = file.data;
  const base = draft?.base ?? latest;
  const text = draft?.text ?? editable(latest?.content ?? '');
  const isDirty = draft !== undefined && draft.text !== editable(draft.base.content);
  const isOutdated =
    isDirty && latest !== undefined && latest.revision !== draft.base.revision && !file.isFetching;
  const bytes = useMemo(() => encoder.encode(text).length, [text]);

  const save = useMutation({
    mutationFn: ({ content, revision }: { content: string; revision: string | null }) =>
      client.call(saveMethod, { instance, content, revision }),
    onSuccess: (saved, { content }) => {
      queries.setQueryData<ClaudeInstructions>(key, saved);
      // Typing may have gone on while the save was under way; keep that on the new version.
      const current = useInstructionDrafts.getState().drafts[edited];
      setDraft(edited, current && current.text !== content ? { ...current, base: saved } : null);
    },
    onError: (failure) => {
      if (toApiError(failure).code === 'instructions_changed') {
        void queries.invalidateQueries({ queryKey: key });
      }
    },
  });

  return {
    file,
    path: base?.path,
    maxBytes: base?.maxBytes ?? 0,
    exists: base?.revision != null,
    text,
    bytes,
    isDirty,
    isOutdated,
    edit: (next: string) => {
      if (!base) return;
      setDraft(edited, next === editable(base.content) ? null : { base, text: next });
    },
    discard: () => setDraft(edited, null),
    /** Starts over from the newest version in Linux, dropping the edits. */
    reload: () => {
      setDraft(edited, null);
      void file.refetch();
    },
    /** Keeps the edits, to replace the newer version with them on the next save. */
    keepMine: () => {
      if (draft && latest) setDraft(edited, { base: latest, text: draft.text });
    },
    save,
    submit: () => {
      if (!base || !isDirty || isOutdated || bytes > base.maxBytes || save.isPending) return;
      save.mutate({ content: text, revision: base.revision });
    },
  };
}
