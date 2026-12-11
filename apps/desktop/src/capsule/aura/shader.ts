// The capsule's light, drawn in one pass over the whole window: the soft halo around the body,
// the glass body with its iridescent rim, the orb, the voice's ribbons, the polishing sweep and a
// few motes of light. Everything is measured from a rounded box's distance field, so edges stay
// sharp at any pixel density and the glow costs no blur passes. GLSL ES 1.0 (WebGL 1).

export const VERTEX_SHADER = `
attribute vec2 aPosition;
void main() {
  gl_Position = vec4(aPosition, 0.0, 1.0);
}
`;

export const FRAGMENT_SHADER = `
precision highp float;

uniform vec2 uSize;
uniform float uDpr;
uniform vec4 uBox;
uniform float uRadius;
uniform vec4 uBody;
uniform float uDark;
uniform float uContrast;
uniform vec4 uOrb;
uniform vec3 uWave;
uniform vec4 uLook;
uniform vec4 uTone;
uniform vec4 uVoice;
uniform vec4 uClock;

const float TAU = 6.2831853;

float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}

float roundBox(vec2 p, vec2 extent, float radius) {
  vec2 q = abs(p) - extent + radius;
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

// Where round the rim a point lies, 0–1 anticlockwise from the right, by arc length, so the
// colours travel round at one pace along the straight edges and the rounded ends alike.
float perimeter(vec2 d, vec2 extent, float radius) {
  float r = max(radius, 0.001);
  float a = max(extent.x - r, 0.0);
  float b = max(extent.y - r, 0.0);
  float arc = 1.5707963 * r;
  // A point inside the straight part belongs to the edge nearest it.
  if (abs(d.x) <= a && abs(d.y) <= b) {
    if (a - abs(d.x) < b - abs(d.y)) {
      d.x = (d.x >= 0.0 ? 1.0 : -1.0) * (a + 1.0);
    } else {
      d.y = (d.y >= 0.0 ? 1.0 : -1.0) * (b + 1.0);
    }
  }
  float s;
  if (d.x > a && abs(d.y) <= b) {
    s = d.y;
  } else if (d.y > b && abs(d.x) <= a) {
    s = b + arc + (a - d.x);
  } else if (d.x < -a && abs(d.y) <= b) {
    s = b + 2.0 * arc + 2.0 * a + (b - d.y);
  } else if (d.y < -b && abs(d.x) <= a) {
    s = 3.0 * b + 3.0 * arc + 2.0 * a + (d.x + a);
  } else if (d.x > a && d.y > b) {
    s = b + r * atan(d.y - b, d.x - a);
  } else if (d.x < -a && d.y > b) {
    s = b + arc + 2.0 * a + r * (atan(d.y - b, d.x + a) - 1.5707963);
  } else if (d.x < -a) {
    s = 3.0 * b + 2.0 * arc + 2.0 * a + r * (atan(d.y + b, d.x + a) + 3.1415927);
  } else {
    s = 3.0 * b + 3.0 * arc + 4.0 * a + r * (atan(d.y + b, d.x - a) + 1.5707963);
  }
  return fract(s / (4.0 * (a + b + arc)));
}

vec3 stop(int i) {
  if (i == 0) return vec3(1.00, 0.58, 0.25);
  if (i == 1) return vec3(1.00, 0.32, 0.55);
  if (i == 2) return vec3(0.69, 0.35, 1.00);
  if (i == 3) return vec3(0.30, 0.46, 1.00);
  return vec3(0.24, 0.78, 1.00);
}

// Amber, rose, violet, blue and cyan, round and round.
vec3 iris(float t) {
  float s = fract(t) * 5.0;
  vec3 sum = vec3(0.0);
  for (int i = 0; i < 5; i++) {
    float d = abs(s - float(i));
    d = min(d, 5.0 - d);
    sum += (1.0 - smoothstep(0.0, 1.0, d)) * stop(i);
  }
  return sum;
}

// The palette as the phase colours it: red-shifted for a failure, mint once pasted, grey when
// dropped. uTone: error, done, cancel, flash.
vec3 tone(float t) {
  vec3 c = iris(t);
  float wave = 0.5 + 0.5 * sin(t * TAU);
  vec3 ember = mix(vec3(1.00, 0.30, 0.33), vec3(1.00, 0.55, 0.32), wave);
  c = mix(c, ember, uTone.x);
  vec3 mint = mix(vec3(0.30, 0.86, 0.56), vec3(0.42, 0.90, 0.86), wave);
  c = mix(c, mint, uTone.y * 0.8);
  float grey = dot(c, vec3(0.299, 0.587, 0.114));
  return mix(c, vec3(grey), uTone.z * 0.85);
}

// Light on dark glows paler; on light it needs depth to show at all.
vec3 lit(vec3 c) {
  float grey = dot(c, vec3(0.299, 0.587, 0.114));
  vec3 deep = clamp(mix(vec3(grey), c, 1.35), 0.0, 1.0) * 0.96;
  vec3 pale = mix(c, vec3(1.0), 0.1);
  return mix(deep, pale, uDark);
}

void main() {
  vec2 p = vec2(gl_FragCoord.x, gl_FragCoord.y) / uDpr;
  float px = 1.0 / uDpr;
  vec2 rel = p - uBox.xy;
  float d = roundBox(rel, uBox.zw, uRadius);
  if (d > 80.0) {
    gl_FragColor = vec4(0.0);
    return;
  }

  float glow = uLook.x;
  float presence = uLook.y;
  float listen = uVoice.z;
  float think = uLook.z;
  float polish = uLook.w;
  float energy = uVoice.x;
  float mood = uVoice.y;
  float flash = uTone.w;
  float flow = uClock.x;
  float time = uClock.w;

  float around = perimeter(rel, uBox.zw, uRadius);
  // Sines of whole turns round the rim: smooth, and seamless where the rim closes.
  float turn = around * TAU;
  float drift = 0.5 + 0.3 * sin(2.0 * turn + flow * 0.7) + 0.2 * sin(3.0 * turn - flow * 0.45);
  float hue = around + flow * 0.09 + drift * 0.3 - mood * 0.12;
  vec3 colour = tone(hue);

  // A comet of light running round the rim while words are recognized.
  float comet = pow(0.5 + 0.5 * cos((around - flow * 0.38) * TAU), 14.0) * think;
  // The polishing sweep: a slanted band crossing the body.
  float sweepX = mix(-uBox.z - 70.0, uBox.z + 70.0, uClock.z);
  float sweepD = rel.x - sweepX + rel.y * 0.7;
  float sweep = exp(-(sweepD * sweepD) / 900.0) * polish;

  // Outside: the halo, gaussian so it is gone before the window's edge.
  float outside = max(d, 0.0);
  float sigma = mix(11.0, 22.0, mood) * (1.0 + 0.8 * flash) + 4.0 * sweep;
  float broad = exp(-(outside * outside) / (2.0 * sigma * sigma));
  float tight = exp(-outside / 3.0);
  float lobes = 0.5 + 0.3 * sin(2.0 * turn - flow * 0.8) + 0.2 * sin(5.0 * turn + flow * 0.6);
  float halo = (broad * (0.4 + 0.6 * lobes) * 0.66 + tight * 0.3) * glow;
  halo *= 1.0 + comet * 0.8 + sweep * 0.6;
  vec2 toEdge = min(p, uSize - p);
  halo *= smoothstep(0.0, 22.0, min(toEdge.x, toEdge.y));
  halo *= mix(0.68, 0.86, uDark);
  vec4 outer = vec4(lit(colour) * halo, halo);

  // Motes of light rising off the body while the voice is strong, and as it settles.
  float moteBand = exp(-outside / 15.0) * smoothstep(1.5, 6.0, outside);
  float moteAmount = (mood * listen * 0.95 + flash * 0.9) * presence * moteBand;
  if (moteAmount > 0.004) {
    vec2 cell = (p + vec2(0.0, -time * 10.0)) / 7.0;
    vec2 id = floor(cell);
    float chance = hash(id);
    vec2 at = vec2(hash(id + 1.7), hash(id + 9.2));
    float spot = length((fract(cell) - at) * 7.0);
    float twinkle = 0.55 + 0.45 * sin(time * (2.0 + 3.0 * chance) + chance * 40.0);
    float size = 0.55 + 0.45 * px;
    float mote = (1.0 - smoothstep(0.0, size, spot)) * step(0.84, chance) * twinkle * moteAmount;
    outer += vec4(lit(tone(hue + 0.25 + chance * 0.3)) * mote, mote) * 0.75;
  }

  // Inside: glass, lit from its rim.
  float inside = 1.0 - smoothstep(-0.5 * px, 0.5 * px, d);
  vec3 body = uBody.rgb;
  float sheen = clamp(rel.y / max(uBox.w, 1.0) * 0.5 + 0.5, 0.0, 1.0);
  body += mix(0.012, 0.03, uDark) * sheen;
  vec3 add = vec3(0.0);
  vec3 over = body;

  float inner = exp(min(d, 0.0) / 4.5) * glow * (0.85 + 0.6 * comet + 0.9 * sweep);
  float rimLine = (1.0 - smoothstep(0.0, 0.8 + px, abs(d + 0.6))) * (0.4 + 0.75 * glow);
  rimLine *= 0.65 + 0.8 * flash + 1.2 * comet + 1.4 * sweep + 0.4 * uContrast;
  float edge = clamp(inner * 0.55 + rimLine * 0.6, 0.0, 1.0);
  add += lit(colour) * edge;
  over = mix(over, lit(colour), edge * 0.55);

  float bodySweep = sweep * 0.12;
  vec3 sweepColour = lit(tone(flow * 0.1 + uClock.z * 0.5));
  add += sweepColour * bodySweep;
  over = mix(over, sweepColour, bodySweep * 0.6);

  // The voice: three ribbons swaying with it, the classic Siri wave.
  if (uWave.z > 0.01 && listen > 0.01) {
    float span = max(uWave.y - uWave.x, 1.0);
    float u = clamp((p.x - uWave.x) / span, 0.0, 1.0);
    float envelope = pow(sin(3.14159 * u), 2.0);
    float wavePhase = uClock.y;
    for (int i = 0; i < 3; i++) {
      float fi = float(i);
      float frequency = TAU * (1.1 + 0.5 * fi);
      float sway = 0.55 + 0.45 * sin(wavePhase * 0.47 + fi * 2.3);
      float y = uWave.z * envelope * sway * sin(u * frequency + wavePhase * (1.0 + 0.28 * fi) + fi * 2.1);
      float dy = rel.y - y;
      float width = 0.7 + 0.55 * envelope;
      float line = exp(-(dy * dy) / (width * width));
      float t = rel.y / (abs(y) < 0.001 ? 0.001 : y);
      float fill = step(0.0, t) * step(t, 1.0) * t * 0.2;
      float strength = (line * 0.9 + fill) * envelope * listen;
      vec3 c = lit(tone(0.08 + fi * 0.31 + flow * 0.04));
      add += c * strength;
      over = mix(over, c, clamp(strength * 0.85, 0.0, 1.0));
    }
    float baseline = exp(-(rel.y * rel.y) / 0.5) * (1.0 - smoothstep(0.0, 0.35, energy)) * 0.18;
    baseline *= envelope * listen;
    add += lit(colour) * baseline;
    over = mix(over, lit(colour), baseline);
  }

  // The orb: a sphere of liquid light, breathing with the voice.
  if (uOrb.z > 0.5 && uOrb.w > 0.001) {
    vec2 o = (p - uOrb.xy) / uOrb.z;
    float r = length(o);
    if (r < 3.2) {
      float cover = 1.0 - smoothstep(1.0 - px / uOrb.z * 0.8, 1.0 + px / uOrb.z * 0.8, r);
      float rr = min(r, 1.0);
      float z = sqrt(max(0.0, 1.0 - rr * rr));
      // Three soft lights drifting inside a glass sphere, as Siri's orb.
      float swirl = flow * 0.05 + mood * 0.08;
      vec3 c = tone(swirl + 0.62) * 0.72;
      for (int i = 0; i < 3; i++) {
        float fi = float(i);
        float speed = 0.55 + 0.2 * fi;
        vec2 at = 0.48 * vec2(cos(flow * speed * 1.9 + fi * 2.1), sin(flow * speed * 1.4 + fi * 1.3));
        vec2 off = o - at;
        float light = exp(-dot(off, off) * (2.2 + 0.7 * fi));
        c = mix(c, tone(swirl + fi * 0.3), clamp(light * (0.9 + 0.2 * energy * listen), 0.0, 1.0));
      }
      vec2 coreAt = o - vec2(-0.22, 0.28);
      float core = exp(-dot(coreAt, coreAt) * 3.0);
      c = mix(c, vec3(1.0), core * (0.12 + 0.18 * energy * listen) * (1.0 - uTone.z));
      float fresnel = pow(1.0 - z, 2.5);
      c = c * (0.72 + 0.34 * z) + tone(swirl + 0.45) * fresnel * 0.35;
      vec3 normal = vec3(o, z);
      float spec = pow(max(0.0, dot(normal, normalize(vec3(-0.45, 0.6, 0.66)))), 22.0);
      c += spec * 0.38 * (1.0 - uTone.z * 0.6);
      c = mix(c, c * 0.62, uTone.z);
      c = mix(c, min(c * 1.2 + 0.05, vec3(1.0)), uTone.y);
      float aura = exp(-max(r - 1.0, 0.0) * 2.6) * (1.0 - cover) * uOrb.w;
      aura *= 0.22 + 0.5 * energy * listen + 0.45 * flash;
      vec3 auraColour = lit(tone(flow * 0.1 + 0.2));
      add += auraColour * aura;
      over = mix(over, auraColour, aura * 0.7);
      float solid = cover * uOrb.w;
      add = mix(add, c - body, solid);
      over = mix(over, c, solid);
    }
  }

  vec3 shade = mix(over, clamp(body + add, 0.0, 1.0), uDark);
  float alpha = uBody.a;
  vec4 innerColour = vec4(shade * alpha, alpha);

  vec4 colourOut = mix(outer, innerColour, inside) * presence;

  // Dither, so the long soft gradients never band.
  float grain = (hash(gl_FragCoord.xy + fract(time) * 61.0) - 0.5) / 255.0;
  colourOut += vec4(grain) * step(0.002, colourOut.a);
  colourOut.a = clamp(colourOut.a, 0.0, 1.0);
  colourOut.rgb = clamp(colourOut.rgb, 0.0, colourOut.a);
  gl_FragColor = colourOut;
}
`;
