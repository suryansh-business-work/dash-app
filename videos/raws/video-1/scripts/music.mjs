// 90 s soundtrack and sound effects, synthesized in code (original, no samples or licensed audio).
// 120 BPM in A minor. Instruments are the ones from core/dashapp/video/music/generate.mjs.
import {writeFileSync, mkdirSync} from 'node:fs';

const SR = 48000;
const DUR = 90;
const N = SR * DUR;
const BEAT = 0.5;
const BAR = 4 * BEAT;

// Buses: drums stay dry; music is ducked by the kick; fx are risers and whooshes.
const bus = () => ({L: new Float32Array(N), R: new Float32Array(N)});
const drums = bus();
const music = bus();
const fx = bus();

const hz = m => 440 * 2 ** ((m - 69) / 12);
const lpA = fc => 1 - Math.exp((-2 * Math.PI * fc) / SR);
let seed = 7;
const noise = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32) * 2 - 1;

function add(b, i, v, pan = 0) {
  if (i < 0 || i >= N) return;
  b.L[i] += v * Math.cos(((pan + 1) * Math.PI) / 4);
  b.R[i] += v * Math.sin(((pan + 1) * Math.PI) / 4);
}

// ---- Chords ----
const CHORDS = [
  {root: 33, notes: [57, 60, 64]}, // Am
  {root: 29, notes: [53, 57, 60]}, // F
  {root: 36, notes: [55, 60, 64]}, // C
  {root: 31, notes: [55, 59, 62]}, // G
];
const chordAt = t => CHORDS[Math.floor(t / BAR) % 4];

// ---- Instruments ----
function kick(t, gain = 1) {
  const s = Math.round(t * SR);
  let ph = 0;
  for (let i = 0; i < SR * 0.45; i++) {
    const x = i / SR;
    const f = 45 + 110 * Math.exp(-x * 28);
    ph += (2 * Math.PI * f) / SR;
    const env = Math.exp(-x * 7.5);
    const click = i < 90 ? noise() * 0.25 * (1 - i / 90) : 0;
    add(drums, s + i, (Math.sin(ph) * env + click) * 0.95 * gain);
  }
}

function clap(t, gain = 1) {
  const s = Math.round(t * SR);
  let lp = 0;
  for (let i = 0; i < SR * 0.22; i++) {
    const x = i / SR;
    // three quick bursts, then a tail
    const burst = x < 0.03 ? Math.exp(-((x % 0.01) * 300)) : Math.exp(-(x - 0.03) * 22);
    const n = noise();
    lp += lpA(1200) * (n - lp);
    add(drums, s + i, (n - lp) * burst * 0.38 * gain, (noise() * 0.2));
  }
}

function hat(t, gain = 1, open = false) {
  const s = Math.round(t * SR);
  let lp = 0;
  const len = open ? 0.28 : 0.05;
  for (let i = 0; i < SR * len; i++) {
    const n = noise();
    lp += lpA(7000) * (n - lp);
    add(drums, s + i, (n - lp) * Math.exp((-i / SR) * (open ? 12 : 70)) * 0.22 * gain, 0.35);
  }
}

/** Detuned saw voice with a low-pass filter, an attack/release envelope and a pan. */
function saw(b, t, len, midi, {gain = 0.1, cutoff = 1800, attack = 0.01, release = 0.1, decay = 0, detune = 0, pan = 0} = {}) {
  const s = Math.round(t * SR);
  const f = hz(midi) * 2 ** (detune / 1200);
  let ph = (noise() + 1) / 2;
  let y1 = 0;
  let y2 = 0;
  const a = lpA(cutoff);
  const total = Math.round((len + release) * SR);
  for (let i = 0; i < total; i++) {
    const x = i / SR;
    ph += f / SR;
    ph -= Math.floor(ph);
    let env = Math.min(1, x / attack);
    if (decay) env *= Math.exp(-x * decay);
    if (x > len) env *= Math.max(0, 1 - (x - len) / release);
    const v = 2 * ph - 1;
    y1 += a * (v - y1);
    y2 += a * (y1 - y2);
    add(b, s + i, y2 * env * gain, pan);
  }
}

function pad(t, len, chord, gain, cutoff) {
  for (const m of chord.notes) {
    for (const [d, p] of [[-9, -0.6], [0, 0], [9, 0.6]]) {
      saw(music, t, len, m, {gain: gain / 3, cutoff, attack: 0.35, release: 0.5, detune: d, pan: p});
    }
  }
}

function bass(t, len, midi, gain = 0.32, cutoff = 420) {
  saw(music, t, len, midi, {gain, cutoff, attack: 0.004, release: 0.04});
  saw(music, t, len, midi + 12, {gain: gain * 0.25, cutoff: cutoff * 2, attack: 0.004, release: 0.04});
}

function pluck(t, midi, gain = 0.09, pan = 0, cutoff = 3200) {
  saw(music, t, 0.18, midi, {gain, cutoff, attack: 0.002, release: 0.1, decay: 9, pan});
}

/** Noise sweep that rises in pitch and volume up to `end`. */
function riser(start, end, gain = 0.25) {
  let y1 = 0;
  let y2 = 0;
  for (let i = Math.round(start * SR); i < Math.round(end * SR); i++) {
    const p = (i / SR - start) / (end - start);
    const a = lpA(300 + 9000 * p * p);
    const n = noise();
    y1 += a * (n - y1);
    y2 += a * (y1 - y2);
    add(fx, i, (y1 - y2 * 0.6) * p * p * gain, Math.sin(p * 20) * 0.5);
  }
}

/** Short filtered-noise whoosh centred on a cut. */
function whoosh(t, gain = 0.16) {
  const len = 0.5;
  let y = 0;
  for (let i = 0; i < len * SR; i++) {
    const p = i / (len * SR);
    const env = Math.sin(Math.PI * p) ** 2;
    y += lpA(600 + 5000 * Math.sin(Math.PI * p)) * (noise() - y);
    add(fx, Math.round((t - len * 0.6) * SR) + i, y * env * gain, (p - 0.5) * 1.4);
  }
}

/** Low boom and noise splash on a big moment. */
function impact(t, gain = 1) {
  kick(t, 1.1 * gain);
  const s = Math.round(t * SR);
  let ph = 0;
  let y = 0;
  for (let i = 0; i < SR * 1.6; i++) {
    const x = i / SR;
    ph += (2 * Math.PI * (38 + 30 * Math.exp(-x * 6))) / SR;
    y += lpA(2500) * (noise() - y);
    add(fx, s + i, (Math.sin(ph) * 0.45 * Math.exp(-x * 2.2) + y * 0.3 * Math.exp(-x * 3)) * gain);
  }
}

// ---- Arrangement ----
// Section boundaries follow the storyboard: explosion, problem, reveal, agents, humans, three levels, finale.
const section = (t) => t < 10 ? 'explode' : t < 22 ? 'tension' : t < 32 ? 'reveal' : t < 52 ? 'agents'
  : t < 62 ? 'human' : t < 78 ? 'tiers' : t < 82 ? 'build' : 'outro';

const kicks = [];
const beatKick = (t, gain = 1) => { kick(t, gain); kicks.push(t); };
const arpeggio = (t0, chord, gain) => {
  const arp = [...chord.notes.map((m) => m + 12), chord.notes[1] + 24];
  for (let s = 0; s < 16; s++) {
    const t = t0 + (s * BEAT) / 4;
    const m = arp[[0, 1, 2, 3, 2, 1, 3, 2][s % 8]];
    const g = (s % 4 === 0 ? 0.07 : 0.045) * gain;
    pluck(t, m, g, s % 2 ? 0.3 : -0.3);
    pluck(t + 0.375, m, g * 0.35, s % 2 ? -0.6 : 0.6, 2200);
  }
};

for (let bar = 0; bar * BAR < DUR; bar++) {
  const t0 = bar * BAR;
  const chord = chordAt(t0);
  const sec = section(t0);
  if (sec === 'explode') {
    pad(t0, BAR, chord, 0.11, 1200 + t0 * 150);
    for (let b = 0; b < 4; b++) {
      const t = t0 + b * BEAT;
      if (t < 7.5) { beatKick(t, 0.8); hat(t + BEAT / 2, 0.8); if (b % 2) clap(t, 0.6); }
      bass(t + BEAT / 2, BEAT / 2 - 0.04, chord.root, 0.24);
    }
    if (t0 < 8) arpeggio(t0, chord, 0.8);
  }
  if (sec === 'tension') {
    pad(t0, BAR, chord, 0.12, 750);
    for (let e = 0; e < 8; e++) {
      const t = t0 + (e * BEAT) / 2;
      bass(t, BEAT / 2 - 0.03, chord.root, 0.2, 240 + (t0 - 10) * 22);
      hat(t + BEAT / 4, 0.4);
    }
    beatKick(t0, 0.65);
    beatKick(t0 + 2 * BEAT, 0.65);
  }
  if (sec === 'reveal') {
    pad(t0, BAR, chord, 0.15, 2400);
    if (t0 >= 24) {
      for (let b = 0; b < 4; b++) { beatKick(t0 + b * BEAT, 0.75); hat(t0 + b * BEAT + BEAT / 2, 0.7); }
      bass(t0, BAR - 0.1, chord.root, 0.22, 320);
      arpeggio(t0, chord, 0.7);
    }
  }
  if (sec === 'agents' || sec === 'tiers') {
    pad(t0, BAR, chord, 0.11, 2200);
    for (let b = 0; b < 4; b++) {
      const t = t0 + b * BEAT;
      beatKick(t, 0.9);
      if (b % 2) clap(t, 0.8);
      hat(t + BEAT / 2, 0.9, b === 3 && bar % 2 === 1);
      hat(t + BEAT / 4, 0.4);
      hat(t + (3 * BEAT) / 4, 0.4);
    }
    for (let e = 0; e < 8; e++) {
      if (e % 2 === 1 || e === 0) bass(t0 + (e * BEAT) / 2, BEAT / 2 - 0.04, chord.root + (e === 5 ? 12 : 0), 0.27);
    }
    arpeggio(t0, chord, 0.9);
  }
  if (sec === 'human') {
    pad(t0, BAR, chord, 0.16, 1500);
    beatKick(t0, 0.7);
    beatKick(t0 + 2 * BEAT, 0.55);
    clap(t0 + 3 * BEAT, 0.45);
    bass(t0, BAR - 0.1, chord.root, 0.2, 300);
    for (let e = 0; e < 8; e++) pluck(t0 + (e * BEAT) / 2, chord.notes[e % 3] + 12, 0.04, e % 2 ? 0.4 : -0.4, 2000);
  }
  if (sec === 'build') {
    pad(t0, BAR, chord, 0.13, 1400 + (t0 - 78) * 900);
    for (let t = t0; t < Math.min(t0 + BAR, 82.4); ) {
      const p = (t - 78) / 4.8;
      clap(t, 0.25 + 0.55 * p);
      bass(t, 0.1, chord.root, 0.2 + 0.1 * p);
      t += p < 0.45 ? BEAT / 2 : p < 0.75 ? BEAT / 4 : BEAT / 8;
    }
  }
}

// Climax and resolve on the logo.
pad(82.8, 6.4, CHORDS[0], 0.2, 2800);
bass(82.8, 5, 33, 0.3, 300);
for (let t = 82.8; t < 87; t += BEAT) { beatKick(t, 0.85); hat(t + BEAT / 2, 0.7); }
arpeggio(82.8, CHORDS[0], 1);
arpeggio(84.8, CHORDS[1], 0.8);
[69, 72, 76, 81, 76, 72, 69].forEach((m, i) => pluck(87 + i * 0.25, m, 0.07 - i * 0.007, i % 2 ? 0.4 : -0.4));

// ---- Sound effects on picture events ----
riser(7, 10, 0.24);
riser(20, 22, 0.3);
riser(30, 32, 0.2);
riser(79, 82.8, 0.34);
for (const [t, g] of [[10, 0.7], [23.9, 1], [32, 0.8], [63, 0.7], [66.4, 0.6], [69.9, 0.6], [82.8, 1.1], [87, 0.5]]) impact(t, g);
for (const t of [2.2, 3.45, 4.6, 5.9, 7.45, 12.0, 13.8, 15.6, 17.4, 19.3, 28.2, 48.6, 52, 74.4, 78]) whoosh(t);
/** Soft interface blip. */
const blip = (t, midi = 88, gain = 0.07) => { pluck(t, midi, gain, 0.2, 6000); pluck(t + 0.07, midi + 7, gain * 0.7, -0.2, 6000); };
/** Low two-tone buzz for a failure. */
const buzz = (t) => { saw(fx, t, 0.14, 44, {gain: 0.16, cutoff: 900}); saw(fx, t + 0.18, 0.22, 43, {gain: 0.16, cutoff: 900}); };
for (const t of [11.0, 12.8, 14.6, 16.4, 18.2]) buzz(t);
for (const t of [37.5, 39.4, 41.3, 43.1, 44.9, 46.5]) blip(t, 84, 0.1);
for (const t of [57.9, 58.5, 59.1, 59.7, 61.6]) blip(t, 91, 0.09);

// ---- Mix ----
const duck = new Float32Array(N).fill(1);
for (const k of kicks) {
  for (let i = 0; i < SR * 0.3; i++) {
    const j = Math.round(k * SR) + i;
    if (j < N) duck[j] = Math.min(duck[j], 1 - 0.55 * Math.exp((-i / SR) * 14));
  }
}
const L = new Float32Array(N);
const R = new Float32Array(N);
let peak = 0;
for (let i = 0; i < N; i++) {
  const t = i / SR;
  const fade = Math.min(1, t / 0.3) * Math.min(1, Math.max(0, (DUR - t) / 1.6));
  L[i] = Math.tanh((drums.L[i] * 0.9 + music.L[i] * duck[i] + fx.L[i]) * 1.1) * fade;
  R[i] = Math.tanh((drums.R[i] * 0.9 + music.R[i] * duck[i] + fx.R[i]) * 1.1) * fade;
  peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
}
const norm = 0.89 / peak;

// ---- Write ----
const wav = Buffer.alloc(44 + N * 4);
wav.write('RIFF', 0); wav.writeUInt32LE(36 + N * 4, 4); wav.write('WAVE', 8);
wav.write('fmt ', 12); wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(2, 22);
wav.writeUInt32LE(SR, 24); wav.writeUInt32LE(SR * 4, 28); wav.writeUInt16LE(4, 32); wav.writeUInt16LE(16, 34);
wav.write('data', 36); wav.writeUInt32LE(N * 4, 40);
for (let i = 0; i < N; i++) {
  wav.writeInt16LE(Math.round(L[i] * norm * 32767), 44 + i * 4);
  wav.writeInt16LE(Math.round(R[i] * norm * 32767), 46 + i * 4);
}
mkdirSync('out', {recursive: true});
writeFileSync('out/music.wav', wav);
console.log('Wrote out/music.wav');
