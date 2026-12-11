import type { AuraFrame } from './motion';
import { FRAGMENT_SHADER, VERTEX_SHADER } from './shader';

// WebGL for the aura: one full-window triangle pair and one fragment shader. A page without
// WebGL (or that loses it) gets `null` and draws the plain glass capsule instead.

/** What the page's appearance asks of the light. */
export interface AuraLook {
  isDark: boolean;
  isContrasted: boolean;
  /** The glass, straight (not premultiplied) RGBA, 0–1. */
  body: readonly [number, number, number, number];
}

const UNIFORMS = [
  'uSize',
  'uDpr',
  'uBox',
  'uRadius',
  'uBody',
  'uDark',
  'uContrast',
  'uOrb',
  'uWave',
  'uLook',
  'uTone',
  'uVoice',
  'uClock',
] as const;

type Uniform = (typeof UNIFORMS)[number];

/** Pixel density is capped: the light is soft, and 3× would only cost more. */
const MAX_DENSITY = 2;

export class AuraRenderer {
  private readonly uniforms: Record<Uniform, WebGLUniformLocation | null>;
  private width = 0;
  private height = 0;
  private density = 1;

  private constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly gl: WebGLRenderingContext,
    program: WebGLProgram,
  ) {
    this.uniforms = Object.fromEntries(
      UNIFORMS.map((name) => [name, gl.getUniformLocation(program, name)]),
    ) as Record<Uniform, WebGLUniformLocation | null>;
  }

  static create(canvas: HTMLCanvasElement): AuraRenderer | null {
    const gl = canvas.getContext('webgl', {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
      depth: false,
      stencil: false,
      preserveDrawingBuffer: false,
      powerPreference: 'low-power',
    });
    if (!gl) return null;
    const program = link(gl);
    return program ? new AuraRenderer(canvas, gl, prepare(gl, program)) : null;
  }

  get isLost(): boolean {
    return this.gl.isContextLost();
  }

  /** Matches the canvas's backing store to its CSS size and the screen's density. */
  resize(width: number, height: number, devicePixelRatio: number): void {
    const density = Math.min(MAX_DENSITY, Math.max(1, devicePixelRatio));
    if (width === this.width && height === this.height && density === this.density) return;
    this.width = width;
    this.height = height;
    this.density = density;
    this.canvas.width = Math.max(1, Math.round(width * density));
    this.canvas.height = Math.max(1, Math.round(height * density));
    this.gl.viewport(0, 0, this.canvas.width, this.canvas.height);
  }

  clear(): void {
    this.gl.clear(this.gl.COLOR_BUFFER_BIT);
  }

  draw(frame: AuraFrame, look: AuraLook): void {
    const { gl, uniforms: u, height } = this;
    // The shader counts from the bottom left, the page from the top left.
    const flip = (y: number) => height - y;
    const { box, orb, wave } = frame;
    gl.uniform2f(u.uSize, this.width, height);
    gl.uniform1f(u.uDpr, this.canvas.width / Math.max(1, this.width));
    gl.uniform4f(
      u.uBox,
      box.x + box.width / 2,
      flip(box.y + box.height / 2),
      box.width / 2,
      box.height / 2,
    );
    gl.uniform1f(u.uRadius, Math.min(box.radius, box.width / 2, box.height / 2));
    gl.uniform4f(u.uBody, ...look.body);
    gl.uniform1f(u.uDark, look.isDark ? 1 : 0);
    gl.uniform1f(u.uContrast, look.isContrasted ? 1 : 0);
    gl.uniform4f(u.uOrb, orb.x, flip(orb.y), orb.radius, orb.radius > 0.5 ? 1 : 0);
    gl.uniform3f(u.uWave, wave.start, wave.end, wave.amplitude);
    gl.uniform4f(u.uLook, frame.glow, frame.presence, frame.think, frame.polish);
    gl.uniform4f(u.uTone, frame.error, frame.done, frame.cancel, frame.flash);
    gl.uniform4f(u.uVoice, frame.energy, frame.mood, frame.listen, 0);
    gl.uniform4f(u.uClock, frame.flow, frame.waveFlow, frame.sweep, frame.time);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
  }
}

/** The full-window quad, and the program made current to draw it. */
function prepare(gl: WebGLRenderingContext, program: WebGLProgram): WebGLProgram {
  const buffer = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const position = gl.getAttribLocation(program, 'aPosition');
  gl.enableVertexAttribArray(position);
  gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);
  // biome-ignore lint/correctness/useHookAtTopLevel: WebGL's useProgram, not a React hook.
  gl.useProgram(program);
  gl.disable(gl.BLEND);
  gl.clearColor(0, 0, 0, 0);
  return program;
}

function link(gl: WebGLRenderingContext): WebGLProgram | null {
  const vertex = compile(gl, gl.VERTEX_SHADER, VERTEX_SHADER);
  const fragment = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT_SHADER);
  const program = gl.createProgram();
  if (!vertex || !fragment || !program) return null;
  gl.attachShader(program, vertex);
  gl.attachShader(program, fragment);
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost()) {
    console.warn('voice capsule: the aura did not link', gl.getProgramInfoLog(program));
    return null;
  }
  return program;
}

function compile(gl: WebGLRenderingContext, kind: number, source: string): WebGLShader | null {
  const shader = gl.createShader(kind);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS) && !gl.isContextLost()) {
    console.warn('voice capsule: the aura did not compile', gl.getShaderInfoLog(shader));
    return null;
  }
  return shader;
}
