import { type AuraInput, type AuraLayout, AuraMotion } from './motion';
import { type AuraLook, AuraRenderer } from './renderer';

// Runs the aura: steps the motion once per display frame and draws it, and clips the page's
// words to the body it draws. Frames run only while a capsule is on screen and something moves;
// under reduced motion a frame is drawn only when something changed.

export interface AuraInputs extends AuraInput {
  /** When the capsule fades away after its phase began, if it leaves on its own (ms). */
  leaving: { delay: number; duration: number } | null;
}

const LEAVE_EASING = 'cubic-bezier(.4, 0, 1, 1)';
/** Under reduced motion a leaving capsule only fades, as quickly as the app's fades. */
const CALM_LEAVE_MS = 100;

export class AuraEngine {
  private renderer: AuraRenderer | null;
  private readonly motion = new AuraMotion();
  private request = 0;
  private lastTime = 0;
  private phaseStartedAt = 0;
  private goneAfter: number | null = null;
  private leave: Animation | null = null;
  private look: AuraLook;
  private isCalm: boolean;
  private readonly stopWatching: () => void;
  private session: string | null = null;
  private isShown = false;

  constructor(
    readonly stage: HTMLElement,
    private readonly canvas: HTMLCanvasElement,
    private readonly onFlat: (isFlat: boolean) => void,
  ) {
    this.renderer = AuraRenderer.create(canvas);
    this.look = readLook(stage);
    this.isCalm = matches('(prefers-reduced-motion: reduce)');
    this.stopWatching = this.watch();
    onFlat(this.renderer === null);
  }

  setInput(input: AuraInputs): void {
    const isNew = input.phase !== this.motion.phase || input.session !== this.session;
    this.session = input.session;
    if (isNew) this.begin(input.leaving);
    this.motion.setInput(input);
    if (input.phase === 'idle') {
      this.stop();
      return;
    }
    this.wake();
  }

  /** Whether the window is on screen: a hidden one draws nothing at all. */
  setShown(isShown: boolean): void {
    this.isShown = isShown;
    if (isShown) this.wake();
    else this.stop();
  }

  /** Where the page laid the capsule's parts out, measured from the stage. */
  setLayout(layout: AuraLayout): void {
    this.motion.setLayout(layout);
    this.wake();
  }

  dispose(): void {
    this.stop();
    this.leave?.cancel();
    this.stopWatching();
  }

  /** A phase began: the stage shows again, and fades away later if this phase leaves. */
  private begin(leaving: AuraInputs['leaving']): void {
    this.phaseStartedAt = performance.now();
    this.leave?.cancel();
    this.leave = null;
    this.goneAfter = leaving ? leaving.delay + leaving.duration : null;
    if (!leaving || typeof this.stage.animate !== 'function') return;
    const duration = this.isCalm ? CALM_LEAVE_MS : leaving.duration;
    this.goneAfter = leaving.delay + duration;
    const away = this.isCalm ? 'none' : 'translateY(3px) scale(0.975)';
    this.leave = this.stage.animate(
      [
        { opacity: 1, transform: 'none' },
        { opacity: 0, transform: away },
      ],
      { delay: leaving.delay, duration, easing: LEAVE_EASING, fill: 'forwards' },
    );
  }

  private wake(): void {
    if (!this.renderer || !this.isShown || this.motion.phase === 'idle') return;
    if (this.isCalm || document.visibilityState === 'hidden') {
      this.motion.step(0, true);
      this.render();
      return;
    }
    if (this.request) return;
    this.lastTime = 0;
    this.request = requestAnimationFrame(this.tick);
  }

  private readonly tick = (now: number) => {
    this.request = 0;
    const seconds = this.lastTime ? Math.min((now - this.lastTime) / 1000, 1 / 20) : 1 / 60;
    this.lastTime = now;
    this.motion.step(seconds, false);
    this.render();
    if (this.keepsMoving(now)) this.request = requestAnimationFrame(this.tick);
  };

  private keepsMoving(now: number): boolean {
    if (!this.isShown || document.visibilityState === 'hidden') return false;
    if (this.goneAfter !== null && now - this.phaseStartedAt > this.goneAfter + 60) {
      this.renderer?.clear();
      return false;
    }
    return !this.motion.isAtRest();
  }

  private stop(): void {
    if (this.request) cancelAnimationFrame(this.request);
    this.request = 0;
    this.renderer?.clear();
    for (const name of ['--aura-clip', '--orb-shift-x', '--orb-shift-y']) {
      this.stage.style.removeProperty(name);
    }
  }

  private render(): void {
    const renderer = this.renderer;
    if (!renderer || renderer.isLost) return;
    const width = this.stage.clientWidth;
    const height = this.stage.clientHeight;
    renderer.resize(width, height, window.devicePixelRatio || 1);
    const frame = this.motion.frame();
    renderer.draw(frame, this.look);
    const { box } = frame;
    const top = box.y;
    const left = box.x;
    const right = width - box.x - box.width;
    const bottom = height - box.y - box.height;
    const style = this.stage.style;
    style.setProperty('--orb-shift-x', `${frame.orbShift.x.toFixed(2)}px`);
    style.setProperty('--orb-shift-y', `${frame.orbShift.y.toFixed(2)}px`);
    style.setProperty(
      '--aura-clip',
      `inset(${top.toFixed(2)}px ${right.toFixed(2)}px ${bottom.toFixed(2)}px ${left.toFixed(2)}px round ${box.radius.toFixed(2)}px)`,
    );
  }

  /** Follows the screen's appearance, accessibility settings, visibility and the GPU. */
  private watch(): () => void {
    const queries = [
      '(prefers-color-scheme: dark)',
      '(prefers-contrast: more)',
      '(prefers-reduced-transparency: reduce)',
      '(prefers-reduced-motion: reduce)',
    ].flatMap((query) => (typeof window.matchMedia === 'function' ? [matchMedia(query)] : []));
    const onLook = () => {
      this.look = readLook(this.stage);
      this.isCalm = matches('(prefers-reduced-motion: reduce)');
      this.wake();
    };
    const onVisibility = () => this.wake();
    const onLost = (event: Event) => {
      event.preventDefault();
      this.stop();
      this.onFlat(true);
    };
    const onRestored = () => {
      this.renderer = AuraRenderer.create(this.canvas);
      this.onFlat(this.renderer === null);
      this.wake();
    };
    for (const query of queries) query.addEventListener('change', onLook);
    document.addEventListener('visibilitychange', onVisibility);
    this.canvas.addEventListener('webglcontextlost', onLost);
    this.canvas.addEventListener('webglcontextrestored', onRestored);
    return () => {
      for (const query of queries) query.removeEventListener('change', onLook);
      document.removeEventListener('visibilitychange', onVisibility);
      this.canvas.removeEventListener('webglcontextlost', onLost);
      this.canvas.removeEventListener('webglcontextrestored', onRestored);
    };
  }
}

function matches(query: string): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia(query).matches;
}

/** The glass colour and appearance as the stylesheet resolves them for this page. */
function readLook(stage: HTMLElement): AuraLook {
  const root = document.documentElement;
  const theme = root.dataset.theme;
  const isDark = theme ? theme === 'dark' : matches('(prefers-color-scheme: dark)');
  const probe = document.createElement('span');
  probe.style.cssText = 'position:absolute;visibility:hidden;color:var(--capsule-glass)';
  stage.append(probe);
  const resolved = getComputedStyle(probe).color;
  probe.remove();
  return {
    isDark,
    isContrasted: matches('(prefers-contrast: more)'),
    body: parseColour(resolved) ?? (isDark ? [0.12, 0.12, 0.14, 0.93] : [1, 1, 1, 0.93]),
  };
}

/** `rgb(…)`/`rgba(…)` as the engine resolves a colour, as 0–1 channels. */
export function parseColour(text: string): [number, number, number, number] | null {
  const numbers = text.match(/-?[\d.]+%?/g);
  if (!text.startsWith('rgb') || !numbers || numbers.length < 3) return null;
  const channel = (value: string) =>
    value.endsWith('%') ? Number.parseFloat(value) / 100 : Number.parseFloat(value) / 255;
  const alpha = numbers[3];
  const [red, green, blue] = numbers.slice(0, 3).map(channel);
  if (red === undefined || green === undefined || blue === undefined) return null;
  const opacity =
    alpha === undefined
      ? 1
      : alpha.endsWith('%')
        ? Number.parseFloat(alpha) / 100
        : Number.parseFloat(alpha);
  return [red, green, blue, opacity];
}
