/**
 * A damped spring: values that chase their target with momentum, so motion never jumps. Stepped
 * in short slices, so a slow frame does not make a stiff spring blow up.
 */
export class Spring {
  value: number;
  velocity = 0;
  target: number;

  constructor(
    value: number,
    readonly stiffness: number,
    readonly damping: number,
  ) {
    this.value = value;
    this.target = value;
  }

  /** Advances `seconds`. */
  step(seconds: number): void {
    let left = Math.min(seconds, 0.1);
    while (left > 0) {
      const slice = Math.min(left, 1 / 240);
      const force = -this.stiffness * (this.value - this.target) - this.damping * this.velocity;
      this.velocity += force * slice;
      this.value += this.velocity * slice;
      left -= slice;
    }
  }

  /** Puts it at `value`, still. */
  snap(value: number = this.target): void {
    this.value = value;
    this.target = value;
    this.velocity = 0;
  }

  isResting(tolerance = 0.002): boolean {
    return Math.abs(this.value - this.target) < tolerance && Math.abs(this.velocity) < tolerance;
  }
}
