// Soundtrack synthesized in code, with the same instruments as video 1 and a warm, light arrangement. Timed from script.json.
import {writeFileSync, mkdirSync, readFileSync} from 'node:fs';

const SR = 48000;
const {duration: DUR, lines} = JSON.parse(readFileSync('script.json', 'utf8'));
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
const kicks = [];
const beatKick = (t, gain) => { kick(t, gain); kicks.push(t); };
// Energy: quiet while the problem is told, a light beat once the idea is on the table, then a held chord to finish.
const IDEA = lines[3].at - 0.4;
const BUILD = lines[6].at - 0.4;
const RUN = lines[10].at - 0.3;
const CONTROL = lines[14].at - 0.4;
const OUTRO = lines[16].at - 0.5;
for (let bar = 0; bar * BAR < DUR; bar++) {
  const t0 = bar * BAR;
  const chord = chordAt(t0);
  const calm = t0 < IDEA || t0 >= OUTRO;
  const full = t0 >= BUILD && t0 < CONTROL;
  pad(t0, BAR, chord, calm ? 0.13 : 0.1, calm ? 1200 : 1700);
  if (t0 >= OUTRO) continue;
  for (let b = 0; b < 4; b++) {
    const t = t0 + b * BEAT;
    if (!calm) {
      beatKick(t, full ? 0.5 : 0.38);
      if (full && b % 2) clap(t, 0.3);
      hat(t + BEAT / 2, 0.45);
      bass(t + BEAT / 2, BEAT / 2 - 0.05, chord.root, 0.17);
    }
    pluck(t, chord.notes[b % 3] + 12, calm ? 0.035 : 0.05, b % 2 ? 0.4 : -0.4, 2600);
    pluck(t + 0.375, chord.notes[(b + 1) % 3] + 12, 0.022, b % 2 ? -0.5 : 0.5, 2000);
  }
}
pad(OUTRO, DUR - OUTRO - 0.5, CHORDS[2], 0.18, 2800);
bass(OUTRO, 6, 36, 0.26, 300);
[72, 76, 79, 84, 79, 76, 72].forEach((m, i) => pluck(OUTRO + 0.4 + i * 0.3, m, 0.07 - i * 0.006, i % 2 ? 0.4 : -0.4));
riser(IDEA - 1.8, IDEA, 0.18);
riser(OUTRO - 1.8, OUTRO, 0.22);
for (const [t, g] of [[IDEA, 0.6], [OUTRO, 0.8]]) impact(t, g);
for (const t of [BUILD, RUN, CONTROL]) whoosh(t);
const blip = (t, midi = 88, gain = 0.08) => { pluck(t, midi, gain, 0.2, 6000); pluck(t + 0.07, midi + 7, gain * 0.7, -0.2, 6000); };
for (const t of [lines[5].at + 0.9, lines[9].at + 1.4, lines[13].at + 2.6]) blip(t);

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
