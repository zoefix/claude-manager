import { useQuery, useQueryClient } from '@tanstack/react-query';
import { startTransition, useOptimistic, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useDaemonMutation, useUpdatePreferences } from '@/ipc/mutations';
import { usePreferences } from '@/ipc/queries';
import type { VoicePreferences, VoiceStatus } from '@/ipc/types';
import { MODELS_KEY } from './useVoiceModels';

/**
 * Whether each key is stored and the built-in styles' shipped texts, which follow the app's
 * language; `voice.setKey` answers the same, so it replaces it at once.
 */
const statusKey = (language: string) => ['voiceSettings', 'status', language] as const;

export type VoiceEdit = (voice: VoicePreferences) => VoicePreferences;

export interface VoiceChoices {
  /** As the person just chose it, while saving goes on; undefined until read. */
  voice: VoicePreferences | undefined;
  /** Shows the change at once and saves the whole section; a refused one goes back. */
  change: (edit: VoiceEdit) => void;
  /** Settles once every change so far has been saved or refused. */
  whenSaved: () => Promise<unknown>;
}

/**
 * Voice input's settings, for the whole section from one place: `prefs.update` replaces them
 * all at once, so every change starts from the last one, even before it is saved.
 */
export function useVoiceChoices(): VoiceChoices {
  const showError = useErrorToast();
  const { data: saved } = usePreferences();
  const update = useUpdatePreferences();
  const [voice, show] = useOptimistic(
    saved?.voice,
    (_current: VoicePreferences | undefined, next: VoicePreferences) => next,
  );
  const latest = useRef(voice);
  latest.current = voice;
  const settled = useRef<Promise<unknown>>(Promise.resolve());

  const send = (edit: VoiceEdit) => {
    const base = latest.current;
    if (!base) return null;
    const next = edit(base);
    latest.current = next;
    const saving = update.mutateAsync({ voice: next }).then(
      () => true,
      (error: unknown) => {
        showError(error);
        return false;
      },
    );
    settled.current = saving;
    return { next, saving };
  };

  return {
    voice,
    change: (edit) => {
      const sent = send(edit);
      if (!sent) return;
      startTransition(async () => {
        show(sent.next);
        await sent.saving;
      });
    },
    whenSaved: () => settled.current,
  };
}

export function useVoiceStatus() {
  const client = useDaemon();
  const { i18n } = useTranslation();
  return useQuery({
    queryKey: statusKey(i18n.language),
    queryFn: () => client.call('voice.status', null),
    staleTime: 0,
    refetchOnMount: 'always',
  });
}

/** `voice.setKey`; its caller resets it once it settles, so the key leaves memory with it. */
export function useSetVoiceKey() {
  const queries = useQueryClient();
  const { i18n } = useTranslation();
  return useDaemonMutation('voice.setKey', {
    // Its variables hold the key: the cache lets go of them as soon as nothing shows the call.
    gcTime: 0,
    onSuccess: (status, { part }) => {
      queries.setQueryData<VoiceStatus>(statusKey(i18n.language), status);
      // Another key may see other models; a list still on its way for the old one is dropped.
      if (part === 'llm') void queries.invalidateQueries({ queryKey: MODELS_KEY });
    },
  });
}
