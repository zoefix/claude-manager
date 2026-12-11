import { Mic, MicOff } from 'lucide-react';
import { type RefObject, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { ChatIconButton } from '@/features/claudeChat/kit/ChatButton';
import { ICON } from '@/features/claudeChat/kit/icons';
import { useHost } from '@/ipc/DaemonProvider';
import { isWindows } from '@/lib/platform';
import { Spinner } from '@/ui/Spinner';
import { hotkeyLabel } from './hotkeyLabel';
import { MicLevel } from './MicLevel';
import { useVoicePreferences } from './useVoicePreferences';
import styles from './VoiceMic.module.css';
import { VoicePreview } from './VoicePreview';
import { noteComposerFocus, registerVoiceComposer } from './voiceComposers';
import { listenToVoice, requestMicrophone, toggleVoice, useVoiceSession } from './voiceSession';
import {
  isActivePhase,
  isMicrophoneBlocked,
  type VoiceAccess,
  type VoicePhase,
} from './voiceState';

export interface VoiceMicProps {
  /** The box's draft key; the shell hands it back with the session's result. */
  draftKey: string;
  field: RefObject<HTMLTextAreaElement | null>;
  /** Sets the box's whole text and caret, for when the field cannot be typed into. */
  onPut: (next: { text: string; caret: number }) => void;
}

/** The microphone in a message box, between the text and Send, while voice input is on. */
export function VoiceMic(props: VoiceMicProps) {
  const { isEnabled, hotkey } = useVoicePreferences();
  const { t } = useTranslation();
  if (!isEnabled) return null;
  return <EnabledMic {...props} keys={hotkeyLabel(hotkey, t, isWindows()) ?? undefined} />;
}

type Look = 'idle' | 'recording' | 'working' | 'denied' | 'elsewhere';

function lookOf(isMine: boolean, phase: VoicePhase, access: VoiceAccess): Look {
  if (isMine && phase === 'recording') return 'recording';
  if (isMine && isActivePhase(phase)) return 'working';
  if (isActivePhase(phase)) return 'elsewhere';
  return isMicrophoneBlocked(access) ? 'denied' : 'idle';
}

function EnabledMic({ draftKey, field, onPut, keys }: VoiceMicProps & { keys?: string }) {
  const { t } = useTranslation();
  const host = useHost();
  const put = useRef(onPut);
  put.current = onPut;
  const isMine = useVoiceSession(
    (store) => store.owner === draftKey && store.state.target === 'composer',
  );
  const phase = useVoiceSession((store) => store.state.phase);
  const access = useVoiceSession((store) => store.access);
  const look = lookOf(isMine, phase, access);
  const isListening = look === 'recording' || look === 'working';

  useEffect(() => listenToVoice(host), [host]);

  useEffect(
    () =>
      registerVoiceComposer(draftKey, {
        field: () => field.current,
        put: (next) => put.current(next),
      }),
    [draftKey, field],
  );

  useEffect(() => {
    const element = field.current;
    if (!element) return;
    const onFocus = () => noteComposerFocus(draftKey);
    if (element.ownerDocument.activeElement === element) onFocus();
    element.addEventListener('focus', onFocus);
    return () => element.removeEventListener('focus', onFocus);
  }, [draftKey, field]);

  const labels: Record<Look, { label: string; hint?: string }> = {
    idle: { label: t('voice.mic.start') },
    recording: { label: t('voice.mic.stop'), hint: t('voice.mic.cancelHint') },
    working: { label: t('voice.mic.working'), hint: t('voice.mic.cancelHint') },
    denied: {
      label: t('voice.mic.denied'),
      hint: t(isWindows() ? 'voice.mic.windows.deniedHint' : 'voice.mic.deniedHint'),
    },
    elsewhere: { label: t('voice.mic.busy') },
  };
  const { label, hint } = labels[look];

  const onPress = () => {
    if (look === 'denied') void requestMicrophone();
    else if (look === 'idle' || look === 'recording') void toggleVoice(draftKey);
  };

  return (
    <span className={styles.mic} data-look={look}>
      {isListening && <VoicePreview placement="box" />}
      <ChatIconButton
        label={label}
        hint={hint}
        keys={look === 'idle' || look === 'recording' ? keys : undefined}
        isDisabled={look === 'elsewhere'}
        isMuted={look === 'denied'}
        icon={<MicFace look={look} />}
        onPress={onPress}
      />
    </span>
  );
}

function MicFace({ look }: { look: Look }) {
  const level = useVoiceSession((store) => (look === 'recording' ? store.state.level : 0));
  const elapsedMs = useVoiceSession((store) => (look === 'recording' ? store.state.elapsedMs : 0));
  return (
    <span key={look} className={styles.face}>
      {look === 'recording' && <MicLevel level={level} elapsedMs={elapsedMs} />}
      {look === 'working' && <Spinner size="small" />}
      {look === 'denied' && <MicOff {...ICON} />}
      {(look === 'idle' || look === 'elsewhere') && <Mic {...ICON} />}
    </span>
  );
}
