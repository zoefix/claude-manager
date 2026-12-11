import { usePreferences } from '@/ipc/queries';
import type { VoiceHotkey } from '@/ipc/types';
import { detectHost } from '@/lib/platform';

export interface VoiceSwitch {
  isEnabled: boolean;
  hotkey: VoiceHotkey | null;
}

/** Development only: `?mockVoice=on` (or `denied`, `fail`) shows the microphone in the preview. */
const isForcedOn: boolean = (() => {
  if (!import.meta.env.DEV || typeof window === 'undefined' || detectHost() === 'tauri')
    return false;
  return new URLSearchParams(window.location.search).has('mockVoice');
})();

/** Whether voice input is on, and its hotkey; off until the settings are read. */
export function useVoicePreferences(): VoiceSwitch {
  const { data } = usePreferences();
  const voice = data?.voice;
  return {
    isEnabled: isForcedOn || voice?.enabled === true,
    hotkey: voice?.hotkey ?? null,
  };
}
