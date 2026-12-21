// Shared look and motion. Every component takes times in seconds of the whole film, so scenes read like the storyboard.
import {createContext, useContext, type CSSProperties, type ReactNode} from 'react';
import {AbsoluteFill, Easing, interpolate, random, spring, useCurrentFrame, useVideoConfig} from 'remotion';
import {loadFont as loadInter} from '@remotion/google-fonts/Inter';
import {loadFont as loadMono} from '@remotion/google-fonts/JetBrainsMono';

export const {fontFamily: SANS} = loadInter('normal', {weights: ['400', '500', '600', '700', '800', '900'], subsets: ['latin']});
export const {fontFamily: MONO} = loadMono('normal', {weights: ['400', '600'], subsets: ['latin']});

// Dark tokens from the website (styles/base/_tokens.scss).
export const C = {
  page: '#0d0c10', card: '#16141a', raised: '#1d1b22', line: '#2c2934', lineStrong: '#423d4c',
  text: '#f3f1f6', soft: '#aaa5b3', muted: '#77727f',
  crimson: '#d10f49', pink: '#ff4d7d', violet: '#b49cff', green: '#6ce9a6', amber: '#ffcc66', red: '#ff6b62',
} as const;

const clamp = {extrapolateLeft: 'clamp', extrapolateRight: 'clamp'} as const;

export const SceneStart = createContext(0);

/** True in the 9:16 composition. Scenes use it to pick their layout. */
export function useReel(): boolean {
  const {width, height} = useVideoConfig();
  return height > width;
}

export function Illustrative() {
  const reel = useReel();
  return <div style={{position: 'absolute', right: reel ? 50 : 44, top: reel ? 134 : 44, fontFamily: SANS, fontSize: reel ? 22 : 18, color: C.muted}}>Illustrative data</div>;
}

/** Seconds since the start of the film. */
export function useT(): number {
  const frame = useCurrentFrame();
  const {fps} = useVideoConfig();
  return useContext(SceneStart) + frame / fps;
}

/** Eased 0 → 1 between two times. */
export function useRamp(from: number, to: number, easing = Easing.bezier(0.22, 1, 0.36, 1)): number {
  return interpolate(useT(), [from, to], [0, 1], {...clamp, easing});
}

export function ramp(t: number, from: number, to: number, easing = Easing.bezier(0.22, 1, 0.36, 1)): number {
  return interpolate(t, [from, to], [0, 1], {...clamp, easing});
}

/** Springy 0 → 1 that starts at `at`. */
export function pop(t: number, at: number, damping = 16): number {
  return spring({frame: (t - at) * 30, fps: 30, config: {damping, mass: 0.7, stiffness: 150}});
}

/** Entrance: fade, unblur and rise. */
export function enter(t: number, at: number, rise = 36, length = 0.55): CSSProperties {
  const p = ramp(t, at, at + length);
  return {opacity: p, transform: `translateY(${(1 - p) * rise}px)`, filter: p < 1 ? `blur(${(1 - p) * 12}px)` : undefined};
}

/** Children are on screen from `from` to `to`, with a short blur cut at both ends. */
export function Shot({from, to, children, zoom = 0.05, style}: {
  from: number; to: number; children: ReactNode; zoom?: number; style?: CSSProperties;
}) {
  const t = useT();
  if (t < from || t >= to) return null;
  const i = ramp(t, from, from + 0.28);
  const o = ramp(t, to - 0.18, to, Easing.in(Easing.cubic));
  const drift = ramp(t, from, to, Easing.linear);
  return <AbsoluteFill style={{
    opacity: i * (1 - o),
    transform: `scale(${1 + 0.09 * (1 - i) + zoom * drift + 0.06 * o})`,
    filter: i < 1 || o > 0 ? `blur(${14 * (1 - i) + 12 * o}px)` : undefined,
    ...style,
  }}>{children}</AbsoluteFill>;
}

/** Words that arrive one by one out of a blur, like the reference's captions. */
export function Words({text, at, size, step = 0.07, color = C.text, accent = [], accentColor = C.pink, weight = 800, style}: {
  text: string; at: number; size: number; step?: number; color?: string; accent?: string[]; accentColor?: string;
  weight?: number; style?: CSSProperties;
}) {
  const t = useT();
  return <div style={{fontFamily: SANS, fontSize: size, fontWeight: weight, letterSpacing: '-0.035em', lineHeight: 1.08,
    textAlign: 'center', display: 'flex', flexWrap: 'wrap', justifyContent: 'center', columnGap: size * 0.26, ...style}}>
    {text.split(' ').map((word, i) => {
      const p = ramp(t, at + i * step, at + i * step + 0.45);
      return <span key={i} style={{display: 'inline-block', opacity: p, filter: p < 1 ? `blur(${(1 - p) * 16}px)` : undefined,
        transform: `translateY(${(1 - p) * size * 0.3}px)`,
        color: accent.includes(word.replace(/[.?!,]/g, '')) ? accentColor : color}}>{word}</span>;
    })}
  </div>;
}

export const Center = ({children, style}: {children: ReactNode; style?: CSSProperties}) =>
  <AbsoluteFill style={{alignItems: 'center', justifyContent: 'center', ...style}}>{children}</AbsoluteFill>;

export function Card({children, style, glow}: {children?: ReactNode; style?: CSSProperties; glow?: string}) {
  return <div style={{background: 'linear-gradient(160deg, rgba(34,31,41,0.96), rgba(18,16,22,0.96))',
    border: `1.5px solid ${glow ?? C.line}`, borderRadius: 20, color: C.text, fontFamily: SANS, overflow: 'hidden',
    boxShadow: glow ? `0 0 40px ${glow}55, 0 30px 70px rgba(0,0,0,0.55)` : '0 30px 70px rgba(0,0,0,0.55)', ...style}}>
    {children}
  </div>;
}

/** App window with a title bar. */
export function Window({title, children, style, glow}: {title: string; children?: ReactNode; style?: CSSProperties; glow?: string}) {
  return <Card glow={glow} style={style}>
    <div style={{display: 'flex', alignItems: 'center', gap: 9, padding: '14px 18px', borderBottom: `1px solid ${C.line}`}}>
      {['#ff5f57', '#febc2e', '#28c840'].map((c) => <span key={c} style={{width: 12, height: 12, borderRadius: 6, background: c}} />)}
      <span style={{marginLeft: 12, fontFamily: MONO, fontSize: 16, color: C.muted}}>{title}</span>
    </div>
    {children}
  </Card>;
}

export function Chip({children, color = C.pink, style}: {children: ReactNode; color?: string; style?: CSSProperties}) {
  return <span style={{display: 'inline-flex', alignItems: 'center', gap: 8, padding: '6px 14px', borderRadius: 999,
    fontFamily: SANS, fontSize: 18, fontWeight: 600, color, background: `${color}1f`, border: `1px solid ${color}55`,
    whiteSpace: 'nowrap', ...style}}>{children}</span>;
}

/** Cursor that glides through [time, x, y] stops and pulses on the times in `clicks`. */
export function Cursor({stops, clicks = []}: {stops: [number, number, number][]; clicks?: number[]}) {
  const t = useT();
  const times = stops.map((s) => s[0]);
  const x = interpolate(t, times, stops.map((s) => s[1]), {...clamp, easing: Easing.inOut(Easing.cubic)});
  const y = interpolate(t, times, stops.map((s) => s[2]), {...clamp, easing: Easing.inOut(Easing.cubic)});
  const click = clicks.find((c) => t >= c && t < c + 0.4);
  const p = click === undefined ? 0 : (t - click) / 0.4;
  return <div style={{position: 'absolute', left: x, top: y, opacity: ramp(t, times[0] - 0.2, times[0])}}>
    {click === undefined ? null : <span style={{position: 'absolute', left: -40, top: -40, width: 80, height: 80, borderRadius: 40,
      border: `3px solid ${C.pink}`, opacity: 1 - p, transform: `scale(${0.3 + p})`}} />}
    <svg width="44" height="44" viewBox="0 0 24 24" style={{filter: 'drop-shadow(0 6px 10px rgba(0,0,0,0.6))',
      transform: `scale(${click === undefined ? 1 : 1 - 0.18 * Math.sin(Math.PI * p)})`}}>
      <path d="M3 2l17 10-7.4 1.6L9.2 21z" fill="#fff" stroke="#111" strokeWidth="1.2" strokeLinejoin="round" />
    </svg>
  </div>;
}

/** Corner brackets framing a box. */
export function Brackets({width, height, progress, color = C.pink}: {width: number; height: number; progress: number; color?: string}) {
  const w = width * (0.6 + 0.4 * progress);
  const h = height * (0.6 + 0.4 * progress);
  const arm = {position: 'absolute' as const, width: 54, height: 54, borderColor: color, borderStyle: 'solid'};
  return <div style={{position: 'absolute', left: `calc(50% - ${w / 2}px)`, top: `calc(50% - ${h / 2}px)`, width: w, height: h, opacity: progress}}>
    <span style={{...arm, left: 0, top: 0, borderWidth: '8px 0 0 8px', borderTopLeftRadius: 14}} />
    <span style={{...arm, right: 0, bottom: 0, borderWidth: '0 8px 8px 0', borderBottomRightRadius: 14}} />
  </div>;
}

/** Slowly turning sphere of dots. */
export function Globe({size, opacity = 0.5, color = '#d9d4e4'}: {size: number; opacity?: number; color?: string}) {
  const t = useT();
  const N = 900;
  const r = size / 2;
  const dots = [];
  for (let i = 0; i < N; i++) {
    const y = 1 - (2 * (i + 0.5)) / N;
    const ring = Math.sqrt(1 - y * y);
    const a = i * 2.39996 + t * 0.35;
    const z = Math.sin(a) * ring;
    if (z < -0.15) continue;
    // clumps of brighter dots suggest land
    const land = Math.sin((i * 2.39996) * 3 + y * 7) + Math.sin(y * 11 + i * 2.39996 * 1.7) > 0.35;
    dots.push(<circle key={i} cx={r + Math.cos(a) * ring * r * 0.98} cy={r + y * r * 0.98} r={(land ? 2.6 : 1.3) * (0.6 + 0.4 * z) * (size / 600)}
      fill={color} opacity={(land ? 0.9 : 0.35) * (0.25 + 0.75 * Math.max(0, z))} />);
  }
  return <svg width={size} height={size} style={{opacity, overflow: 'visible'}}>{dots}</svg>;
}

/** Full-frame dark backdrop: two soft lights in the section's colour, a fine grid, dust and a vignette. */
export function Backdrop({a, b}: {a: string; b: string}) {
  const t = useT();
  const {width, height} = useVideoConfig();
  return <AbsoluteFill style={{background: C.page}}>
    <AbsoluteFill style={{background: `radial-gradient(48% 55% at ${24 + 8 * Math.sin(t * 0.23)}% ${20 + 6 * Math.cos(t * 0.19)}%, ${a}38, transparent 70%),
      radial-gradient(52% 58% at ${78 + 7 * Math.cos(t * 0.17)}% ${82 + 6 * Math.sin(t * 0.21)}%, ${b}30, transparent 70%)`}} />
    <AbsoluteFill style={{backgroundImage: 'linear-gradient(rgba(255,255,255,0.035) 1px, transparent 1px), linear-gradient(90deg, rgba(255,255,255,0.035) 1px, transparent 1px)',
      backgroundSize: '96px 96px', backgroundPosition: `0px ${(t * 9) % 96}px`,
      maskImage: 'radial-gradient(70% 70% at 50% 45%, #000, transparent)'}} />
    <svg width={width} height={height} style={{position: 'absolute'}}>
      {Array.from({length: 70}, (_, i) => <circle key={i} cx={random(`x${i}`) * width}
        cy={(random(`y${i}`) * height - t * (6 + random(`v${i}`) * 16) + height * 9) % height} r={1 + random(`r${i}`) * 1.6}
        fill="#fff" opacity={0.08 + random(`o${i}`) * 0.2} />)}
    </svg>
    <AbsoluteFill style={{background: 'radial-gradient(90% 90% at 50% 50%, transparent 55%, rgba(0,0,0,0.6))'}} />
  </AbsoluteFill>;
}

// Logo grid: a copy of website/src/data/brand.ts.
const ROWS: [number, number][] = [[9, 11], [8, 12], [6, 14], [5, 14], [4, 15], [4, 15], [5, 14]];
const BARS: [number, number][] = [[2, 2], [4, 3], [6, 2]];

/** The pixel-cloud mark. With `at`, the cells assemble from that time. */
export function LogoMark({width, at}: {width: number; at?: number}) {
  const t = useT();
  return <svg width={width} height={(width * 20) / 47} viewBox="0 0 47 20" shapeRendering="crispEdges" style={{overflow: 'visible'}}>
    {ROWS.flatMap(([from, to], row) => Array.from({length: to - from + 1}, (_, i) => {
      const col = from + i;
      const s = at === undefined ? 1 : pop(t, at + (col + row * 1.4) * 0.025, 12);
      return <rect key={`${row}-${col}`} x={col * 3 + 1 - s} y={row * 3 + 1 - s} width={2 * s} height={2 * s} fill={C.text}
        opacity={Math.min(1, s * 1.5)} />;
    }))}
    {BARS.map(([row, length], i) => {
      const s = at === undefined ? 1 : ramp(t, at + 0.45 + i * 0.08, at + 0.9 + i * 0.08);
      const w = length * 3 - 1;
      return <rect key={row} x={-14 * (1 - s)} y={row * 3} width={w * s} height={2} fill={C.pink} />;
    })}
  </svg>;
}

export const Wordmark = ({size}: {size: number}) =>
  <span style={{fontFamily: SANS, fontSize: size, fontWeight: 800, letterSpacing: '-0.04em', color: C.text}}>
    dashapp<span style={{color: C.pink}}>.</span><span style={{fontWeight: 500, color: C.soft}}>cloud</span>
  </span>;
