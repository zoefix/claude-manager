import type { VoicePhase } from '@/features/voice/voiceState';
import { Spring } from './spring';

// The capsule's motion: where its body is, how strongly it glows and in which colours, all as
// springs chasing what the phase, the voice and the page's layout ask for. Pure: the renderer
// draws a frame of it, the page clips its words to the body it describes.

/** Where things are, in CSS pixels from the stage's top left. */
export interface AuraLayout {
  /** The session the layout was measured for: only its own may open the capsule. */
  session: string | null;
  box: { x: number; y: number; width: number; height: number; radius: number };
  orb: { x: number; y: number; radius: number } | null;
  wave: { start: number; end: number; height: number } | null;
}

export interface AuraInput {
  session: string | null;
  phase: VoicePhase;
  level: number;
}

export interface AuraFrame {
  box: { x: number; y: number; width: number; height: number; radius: number };
  orb: { x: number; y: number; radius: number };
  /** How far the orb still is from where the page laid it out, for the glyph riding on it. */
  orbShift: { x: number; y: number };
  wave: { start: number; end: number; amplitude: number };
  listen: number;
  think: number;
  polish: number;
  done: number;
  error: number;
  cancel: number;
  presence: number;
  energy: number;
  mood: number;
  flash: number;
  glow: number;
  flow: number;
  waveFlow: number;
  sweep: number;
  time: number;
}

/** How long the failure card's colours keep drifting before they come to rest. */
const CARD_DRIFT_SECONDS = 4;
/** The ring of body around the orb when the capsule is born from it. */
const ORB_RING = 10;

/** A level, 0–1 from -60 to 0 dBFS, as the voice's strength: room noise stays near zero. */
export function voiceEnergy(level: number): number {
  if (!Number.isFinite(level)) return 0;
  const x = Math.min(1, Math.max(0, (level - 0.16) / (0.82 - 0.16)));
  return x * x * (3 - 2 * x);
}

const geometry = (value: number) => new Spring(value, 280, 27);
const blend = (value: number) => new Spring(value, 120, 22);

export class AuraMotion {
  private readonly box = {
    x: geometry(0),
    y: geometry(0),
    width: geometry(0),
    height: geometry(0),
    radius: geometry(0),
  };
  private readonly orb = {
    x: new Spring(0, 260, 26),
    y: new Spring(0, 260, 26),
    radius: new Spring(0, 420, 20),
  };
  private readonly energy = new Spring(0, 300, 26);
  private readonly mood = new Spring(0, 9, 6);
  private readonly speed = new Spring(0, 20, 9);
  private readonly presence = new Spring(0, 160, 22);
  private readonly weights = {
    listen: blend(0),
    think: blend(0),
    polish: blend(0),
    done: blend(0),
    error: blend(0),
    cancel: blend(0),
  };
  private flash = 0;
  private flow = 0;
  private waveFlow = 0;
  private sweep = 0;
  private time = 0;
  /** Seconds in the current phase. */
  private inPhase = 0;
  private input: AuraInput = { session: null, phase: 'idle', level: 0 };
  private layout: AuraLayout | null = null;
  /** A session started and its capsule has not been born yet. */
  private isOpening = false;

  setInput(input: AuraInput): void {
    const before = this.input;
    this.input = input;
    if (input.phase === 'idle') {
      this.isOpening = false;
      return;
    }
    if (before.phase === 'idle' || before.session !== input.session) this.isOpening = true;
    if (before.phase !== input.phase) {
      this.inPhase = 0;
      if (input.phase === 'done') this.flash = 1;
    }
    this.open();
    this.retarget();
  }

  setLayout(layout: AuraLayout | null): void {
    this.layout = layout;
    this.open();
    this.retarget();
  }

  get phase(): VoicePhase {
    return this.input.phase;
  }

  /** The first frame of a session: an orb that will stretch into the capsule. */
  private open(): void {
    const layout = this.layout;
    if (!this.isOpening || !layout || layout.session !== this.input.session) return;
    this.isOpening = false;
    const centre = layout.orb ?? {
      x: layout.box.x + layout.box.width / 2,
      y: layout.box.y + layout.box.height / 2,
      radius: Math.min(layout.box.width, layout.box.height) / 2 - ORB_RING,
    };
    const size = 2 * (centre.radius + ORB_RING);
    this.box.x.snap(centre.x - size / 2);
    this.box.y.snap(centre.y - size / 2);
    this.box.width.snap(size);
    this.box.height.snap(size);
    this.box.radius.snap(size / 2);
    this.orb.x.snap(centre.x);
    this.orb.y.snap(centre.y);
    this.orb.radius.snap(0);
    this.presence.snap(0);
    this.energy.snap(0);
    this.mood.snap(0);
    for (const weight of Object.values(this.weights)) weight.snap(0);
    this.speed.snap(0);
    this.flow = Math.random() * 40;
    this.waveFlow = 0;
    this.sweep = 0;
    this.retarget();
    for (const weight of Object.values(this.weights)) weight.snap();
  }

  private retarget(): void {
    const { phase, level } = this.input;
    const layout = this.layout;
    const isListening = phase === 'recording';
    if (layout) {
      const { box } = layout;
      this.box.x.target = box.x;
      this.box.y.target = box.y;
      this.box.width.target = box.width;
      this.box.height.target = box.height;
      this.box.radius.target = Math.min(box.radius, box.height / 2, box.width / 2);
      if (layout.orb) {
        this.orb.x.target = layout.orb.x;
        this.orb.y.target = layout.orb.y;
        this.orb.radius.target = layout.orb.radius;
      }
    }
    this.energy.target = isListening ? voiceEnergy(level) : 0;
    this.mood.target = this.energy.target;
    this.presence.target = phase === 'idle' ? 0 : 1;
    const weights = this.weights;
    weights.listen.target = isListening ? 1 : 0;
    weights.think.target = phase === 'transcribing' ? 1 : 0;
    weights.polish.target = phase === 'polishing' || phase === 'inserting' ? 1 : 0;
    weights.done.target = phase === 'done' ? 1 : 0;
    weights.error.target = phase === 'failed' ? 1 : 0;
    weights.cancel.target = phase === 'cancelled' ? 1 : 0;
    this.speed.target = this.flowSpeed();
  }

  /** How fast the colours drift, in turns of the palette per second. */
  private flowSpeed(): number {
    const weights = this.weights;
    const isResting = this.input.phase === 'failed' && this.inPhase > CARD_DRIFT_SECONDS;
    return (
      weights.listen.value * (0.45 + 1.1 * this.mood.value) +
      weights.think.value * 0.28 +
      weights.polish.value * 0.7 +
      weights.done.value * 0.22 +
      weights.error.value * (isResting ? 0 : 0.14)
    );
  }

  /** Advances `seconds`; `isCalm` (reduced motion) puts everything where it is going at once. */
  step(seconds: number, isCalm: boolean): void {
    this.inPhase += seconds;
    this.retarget();
    if (isCalm) {
      for (const spring of this.springs()) spring.snap();
      this.flash = 0;
      return;
    }
    for (const spring of this.springs()) spring.step(seconds);
    this.flash *= Math.exp(-seconds * 3.4);
    this.flow += this.speed.value * seconds;
    this.waveFlow += seconds * (1.4 + 5.2 * this.energy.value) * this.weights.listen.value;
    this.sweep = (this.sweep + seconds / 1.8) % 1;
    this.time += seconds;
  }

  /** Nothing is moving any more, so frames may stop until something changes. */
  isAtRest(): boolean {
    if (this.input.phase === 'idle') return true;
    if (this.isOpening) return false;
    if (this.speed.target > 0.002 || this.flash > 0.002) return false;
    return this.springs().every((spring) => spring.isResting(0.01));
  }

  frame(): AuraFrame {
    const weights = this.weights;
    const energy = Math.max(0, this.energy.value);
    const listen = weights.listen.value;
    const orbRadius = Math.max(0, this.orb.radius.value) * (1 + 0.1 * energy * listen);
    const wave = this.layout?.wave;
    const glow =
      listen * (0.4 + 0.6 * energy) +
      weights.think.value * 0.3 +
      weights.polish.value * 0.44 +
      weights.done.value * (0.42 + 0.7 * this.flash) +
      weights.error.value * 0.34;
    return {
      box: {
        x: this.box.x.value,
        y: this.box.y.value,
        width: Math.max(0, this.box.width.value),
        height: Math.max(0, this.box.height.value),
        radius: Math.max(0, this.box.radius.value),
      },
      orb: { x: this.orb.x.value, y: this.orb.y.value, radius: orbRadius },
      orbShift: {
        x: this.orb.x.value - this.orb.x.target,
        y: this.orb.y.value - this.orb.y.target,
      },
      wave: {
        start: wave?.start ?? 0,
        end: wave?.end ?? 0,
        amplitude: wave ? (wave.height / 2) * (0.1 + 0.9 * energy) * listen : 0,
      },
      listen,
      think: weights.think.value,
      polish: weights.polish.value,
      done: weights.done.value,
      error: weights.error.value,
      cancel: weights.cancel.value,
      presence: Math.min(1, Math.max(0, this.presence.value)),
      energy,
      mood: Math.max(0, this.mood.value),
      flash: this.flash,
      glow: glow * Math.min(1, Math.max(0, this.presence.value)),
      flow: this.flow,
      waveFlow: this.waveFlow,
      sweep: this.sweep,
      time: this.time,
    };
  }

  private springs(): Spring[] {
    return [
      ...Object.values(this.box),
      ...Object.values(this.orb),
      ...Object.values(this.weights),
      this.energy,
      this.mood,
      this.speed,
      this.presence,
    ];
  }
}
