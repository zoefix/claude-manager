import { useEffect } from 'react';
import { suspendVoiceHotkey } from './shell';

/** Well inside the 30 seconds after which the shell resumes the hotkey by itself. */
export const SUSPENSION_RENEWAL_MS = 10_000;

/**
 * Keeps the global hotkey out of the way while `isSuspended`: pressing the current hotkey in
 * the recorder records it instead of starting to talk, and a combination reaches the page
 * instead of being swallowed. Resumed as soon as it is false or the component goes.
 */
export function useHotkeySuspension(isSuspended: boolean): void {
  useEffect(() => {
    if (!isSuspended) return;
    void suspendVoiceHotkey(true);
    const renewal = window.setInterval(() => void suspendVoiceHotkey(true), SUSPENSION_RENEWAL_MS);
    return () => {
      window.clearInterval(renewal);
      void suspendVoiceHotkey(false);
    };
  }, [isSuspended]);
}
