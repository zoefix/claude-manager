import { useEffect } from 'react';
import { useHost } from '@/ipc/DaemonProvider';
import { useVoicePreferences } from './useVoicePreferences';
import { VoicePreview } from './VoicePreview';
import { useComposerMounted } from './voiceComposers';
import { listenToVoice, useVoiceSession } from './voiceSession';
import { isActivePhase } from './voiceState';

/**
 * Voice input for the whole main window, while it is on: follows the shell's events on every page,
 * so a session the hotkey starts here is heard even with no message box on the page, and shows
 * that session near the window's bottom edge when no box on the page shows it.
 */
export function VoiceWindow() {
  const { isEnabled } = useVoicePreferences();
  const host = useHost();
  useEffect(() => {
    if (isEnabled) listenToVoice(host);
  }, [isEnabled, host]);
  const owner = useVoiceSession((store) => store.owner);
  const isIntoBox = useVoiceSession(
    (store) => store.state.target === 'composer' && isActivePhase(store.state.phase),
  );
  const isOwnerShown = useComposerMounted(owner);
  if (!isEnabled || !isIntoBox || isOwnerShown) return null;
  return <VoicePreview placement="window" />;
}
