import { CircleAlert } from 'lucide-react';
import { type KeyboardEvent, useEffect, useId, useRef, useState } from 'react';
import { classNames } from './classNames';
import styles from './HotkeyRecorder.module.css';

/** What was pressed, by `KeyboardEvent.code`. */
export interface KeyCapture {
  /** The key that is not a modifier; null when modifiers alone were pressed and let go. */
  key: string | null;
  /** The modifiers held with the key, or all those pressed when `key` is null. */
  modifiers: readonly string[];
}

export interface Keycap {
  text: string;
  /** How a screen reader should say it, such as 「右 Option」 for 「右 ⌥」. */
  spoken: string;
}

const MODIFIER_CODES = new Set([
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'ShiftLeft',
  'ShiftRight',
  'MetaLeft',
  'MetaRight',
  'OSLeft',
  'OSRight',
  'Fn',
]);

export function isModifierCode(code: string): boolean {
  return MODIFIER_CODES.has(code);
}

export interface HotkeyRecorderProps {
  /** The keys set now. */
  value: readonly Keycap[];
  /** The modifiers held so far while recording. */
  held: (codes: readonly string[]) => readonly Keycap[];
  /** Keys were pressed: the problem to show while recording goes on, or null to take them. */
  onCapture: (capture: KeyCapture) => string | null;
  /** Shown while waiting for keys, such as 「按下新的快捷鍵」. */
  prompt: string;
  /** How to stop, such as 「Esc 取消」. */
  cancelHint: string;
  /** Names the control together with what is set, such as 「快捷鍵：右 Option」. */
  'aria-label': string;
  'aria-describedby'?: string;
  /**
   * Listening starts (true) and ends (false): keys taken, Esc, leaving the control, a second
   * press, or the control going away.
   */
  onListeningChange?: (isListening: boolean) => void;
  isDisabled?: boolean;
  className?: string;
}

function Caps({ keys }: { keys: readonly Keycap[] }) {
  return (
    <span className={styles.caps} aria-hidden="true">
      {keys.map((key, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: keycaps have no identity but their place.
        <kbd key={index} className={styles.cap}>
          {key.text}
        </kbd>
      ))}
    </span>
  );
}

/**
 * Records a keyboard shortcut: press it, then the keys. A lone modifier counts once it is let
 * go, so a side of Option or Shift can be the whole shortcut; Esc gives up, and so does
 * leaving the control. Every key goes to the recorder while it listens, Tab and Enter included.
 */
export function HotkeyRecorder({
  value,
  held: heldCaps,
  onCapture,
  prompt,
  cancelHint,
  'aria-label': label,
  'aria-describedby': describedBy,
  onListeningChange,
  isDisabled,
  className,
}: HotkeyRecorderProps) {
  const [isRecording, setRecording] = useState(false);
  const [held, setHeld] = useState<readonly string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const holding = useRef<string[]>([]);
  const gesture = useRef<{ pressed: string[]; hasKey: boolean }>({ pressed: [], hasKey: false });
  const problemId = useId();
  const listening = useRef(onListeningChange);
  listening.current = onListeningChange;

  useEffect(() => {
    if (!isRecording) return;
    listening.current?.(true);
    return () => listening.current?.(false);
  }, [isRecording]);

  const reset = () => {
    holding.current = [];
    gesture.current = { pressed: [], hasKey: false };
    setHeld([]);
  };
  const stop = () => {
    setRecording(false);
    setProblem(null);
    reset();
  };
  const take = (capture: KeyCapture) => {
    const refusal = onCapture(capture);
    if (refusal === null) stop();
    else setProblem(refusal);
  };

  const keyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!isRecording) return;
    event.preventDefault();
    event.stopPropagation();
    const code = event.code;
    if (event.repeat || !code || code === 'Unidentified') return;
    if (code === 'Escape' && holding.current.length === 0) {
      stop();
      return;
    }
    if (isModifierCode(code)) {
      if (!holding.current.includes(code)) holding.current = [...holding.current, code];
      if (!gesture.current.pressed.includes(code)) gesture.current.pressed.push(code);
      setHeld(holding.current);
      return;
    }
    gesture.current.hasKey = true;
    take({ key: code, modifiers: holding.current });
  };

  const keyUp = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (!isRecording) return;
    event.preventDefault();
    event.stopPropagation();
    if (!isModifierCode(event.code)) return;
    holding.current = holding.current.filter((code) => code !== event.code);
    setHeld(holding.current);
    if (holding.current.length > 0) return;
    const { pressed, hasKey } = gesture.current;
    gesture.current = { pressed: [], hasKey: false };
    if (!hasKey && pressed.length > 0) take({ key: null, modifiers: pressed });
  };

  const holdingCaps = heldCaps(held);
  return (
    <div className={classNames(styles.recorder, className)}>
      <button
        type="button"
        className={styles.box}
        data-recording={isRecording || undefined}
        data-invalid={problem ? true : undefined}
        disabled={isDisabled}
        aria-label={isRecording ? prompt : label}
        aria-describedby={
          [problem ? problemId : null, describedBy].filter(Boolean).join(' ') || undefined
        }
        onClick={() => (isRecording ? stop() : setRecording(true))}
        onKeyDown={keyDown}
        onKeyUp={keyUp}
        onBlur={() => {
          if (isRecording) stop();
        }}
      >
        {!isRecording ? (
          <Caps keys={value} />
        ) : holdingCaps.length > 0 ? (
          <Caps keys={holdingCaps} />
        ) : (
          <span className={styles.prompt} aria-hidden="true">
            {prompt}
          </span>
        )}
        {isRecording && (
          <span className={styles.hint} aria-hidden="true">
            {cancelHint}
          </span>
        )}
      </button>
      {/* What the eye sees in the box while listening: the prompt, then the keys held. */}
      <span className="visually-hidden" role="status" aria-live="polite" aria-atomic="true">
        {isRecording
          ? holdingCaps.length > 0
            ? holdingCaps.map((key) => key.spoken).join(' ')
            : prompt
          : ''}
      </span>
      {problem && (
        <p id={problemId} className={styles.problem} role="alert">
          <CircleAlert aria-hidden="true" />
          <span>{problem}</span>
        </p>
      )}
    </div>
  );
}
