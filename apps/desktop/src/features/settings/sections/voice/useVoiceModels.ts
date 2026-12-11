import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ListVoiceModels, VoiceLlmProtocol } from '@/ipc/types';
import { useDebounced } from '@/lib/useDebounced';

/** Every list asked for; saving a new language model key reads them again. */
export const MODELS_KEY = ['voiceSettings', 'models'] as const;

/** Protocol and address changes settle this long before the service is asked. */
export const MODELS_SETTLE_MS = 400;

/**
 * The models the language model service lists for this protocol and address, with the saved
 * key: read when shown, and again once a change has settled. Each request has its own cache
 * entry, so an answer for what was set before never shows for what is set now.
 */
export function useVoiceModels(
  protocol: VoiceLlmProtocol,
  baseUrl: string,
  hasKey: boolean | undefined,
) {
  const client = useDaemon();
  const wanted = JSON.stringify({ protocol, baseUrl } satisfies ListVoiceModels);
  const settled = useDebounced(wanted, MODELS_SETTLE_MS);
  const query = useQuery({
    queryKey: [...MODELS_KEY, settled],
    queryFn: () => client.call('voice.models', JSON.parse(settled) as ListVoiceModels),
    enabled: hasKey === true,
    staleTime: 0,
    refetchOnMount: 'always',
    retry: false,
  });
  return { ...query, isSettling: settled !== wanted };
}
