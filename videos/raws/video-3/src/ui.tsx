import type {CSSProperties, ReactNode} from 'react';
import {C, MONO, pop, ramp, SANS, useT} from '../../video-1/src/kit';
import {BUILD, CONTROL, CTA, IDEA, L, RUN} from './time';

/** Asha, the owner in the story: a drawn character, not a real person. */
export function Asha({size}: {size: number}) {
  return <svg width={size} height={size} viewBox="0 0 100 100" style={{display: 'block', margin: '0 auto', flex: 'none'}}>
    <defs><clipPath id="face"><circle cx="50" cy="50" r="48" /></clipPath></defs>
    <circle cx="50" cy="50" r="48" fill="#3a2f57" />
    <g clipPath="url(#face)">
      <circle cx="50" cy="20" r="13" fill="#231a1c" />
      <path d="M22 62C18 32 32 22 50 22s32 10 28 40z" fill="#231a1c" />
      <path d="M16 100c2-20 16-27 34-27s32 7 34 27z" fill="#d10f49" />
      <path d="M36 100l3-22h22l3 22z" fill="#f3f1f6" />
      <rect x="43" y="62" width="14" height="14" rx="6" fill="#b97a56" />
      <ellipse cx="50" cy="48" rx="21" ry="23" fill="#c98a63" />
      <path d="M29 46c1-17 10-21 21-21s20 4 21 21c-8-2-13-6-16-12-5 7-15 11-26 12z" fill="#231a1c" />
      <circle cx="42" cy="50" r="2.4" fill="#231a1c" />
      <circle cx="58" cy="50" r="2.4" fill="#231a1c" />
      <path d="M42 59c4 4.5 12 4.5 16 0" fill="none" stroke="#5a2b22" strokeWidth="2.4" strokeLinecap="round" />
    </g>
    <circle cx="50" cy="50" r="48" fill="none" stroke="#ff4d7d" strokeWidth="2.5" />
  </svg>;
}

const STEPS = ['Idea', 'Plan', 'Build', 'Launch', 'Run'];

/** Where Asha is on the way, shown from the first step to the last. */
export function Progress() {
  const t = useT();
  const shown = ramp(t, IDEA, IDEA + 0.5) * (1 - ramp(t, CTA - 0.3, CTA));
  const active = t < L[4] ? 0 : t < BUILD ? 1 : t < L[9] ? 2 : t < RUN ? 3 : t < CONTROL ? 4 : 5;
  return <div style={{position: 'absolute', top: 36, left: 0, right: 0, display: 'flex', justifyContent: 'center', alignItems: 'center', gap: 14, opacity: shown}}>
    {STEPS.map((step, i) => {
      const done = i < active;
      const now = i === active;
      return <div key={step} style={{display: 'flex', alignItems: 'center', gap: 14}}>
        {i ? <span style={{width: 44, height: 3, background: i <= active ? C.pink : C.lineStrong}} /> : null}
        <span style={{display: 'flex', alignItems: 'center', gap: 10, fontFamily: SANS, fontSize: 24, fontWeight: now ? 800 : 600,
          color: now ? C.text : done ? C.soft : C.muted}}>
          <span style={{width: 34, height: 34, borderRadius: 17, display: 'grid', placeItems: 'center', fontSize: 18,
            background: now ? C.crimson : done ? '#3a1a29' : 'transparent', border: `2px solid ${now || done ? C.pink : C.lineStrong}`}}>
            {done ? '✓' : i + 1}
          </span>
          {step}
        </span>
      </div>;
    })}
  </div>;
}

export function ExampleLabel() {
  const t = useT();
  return <div style={{position: 'absolute', right: 44, top: 44, fontFamily: SANS, fontSize: 18, color: C.muted, opacity: 1 - ramp(t, CTA - 0.3, CTA)}}>
    Example story · sample data
  </div>;
}

/** A chat message that pops in at `at`. `mine` puts it on the right. */
export function Bubble({at, mine, children, style}: {at: number; mine?: boolean; children: ReactNode; style?: CSSProperties}) {
  const t = useT();
  if (t < at) return null;
  const p = pop(t, at);
  return <div style={{alignSelf: mine ? 'flex-end' : 'flex-start', maxWidth: '86%', padding: '14px 20px', borderRadius: 20,
    borderBottomRightRadius: mine ? 5 : 20, borderBottomLeftRadius: mine ? 20 : 5, background: mine ? '#4a1630' : '#2a2732',
    color: C.text, fontFamily: SANS, fontSize: 26, lineHeight: 1.35, opacity: Math.min(1, p * 1.4),
    transform: `scale(${0.85 + 0.15 * p})`, transformOrigin: mine ? 'right bottom' : 'left bottom', ...style}}>{children}</div>;
}

/** Text typed between two times, with a caret while typing. */
export function Typed({text, from, to}: {text: string; from: number; to: number}) {
  const t = useT();
  const n = Math.round(text.length * ramp(t, from, to, (x) => x));
  return <>{text.slice(0, n)}{t >= from && t < to + 0.6 ? <span style={{fontFamily: MONO, color: C.pink}}>▍</span> : null}</>;
}

export function Tick({on, size = 30, color = C.green}: {on: number; size?: number; color?: string}) {
  const t = useT();
  const p = pop(t, on, 11);
  return <span style={{width: size, height: size, borderRadius: size / 2, flex: 'none', display: 'grid', placeItems: 'center',
    border: `2px solid ${t >= on ? color : C.lineStrong}`, background: t >= on ? `${color}26` : 'transparent'}}>
    <span style={{fontFamily: SANS, fontSize: size * 0.62, fontWeight: 900, color, transform: `scale(${t >= on ? p : 0})`}}>✓</span>
  </span>;
}
