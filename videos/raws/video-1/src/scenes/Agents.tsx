// 32–52s: an orchestrator hands work to six specialists, and each returns evidence to one engine.
import type {ReactNode} from 'react';
import {AbsoluteFill, random} from 'remotion';
import {C, Card, Chip, enter, MONO, Illustrative, pop, ramp, SANS, useReel, useT, Words} from '../kit';

const LANDSCAPE = {w: 520, h: 232, cols: [130, 700, 1270], rows: [258, 514], hubY: 160, engineY: 830, engineX: 960, engineSide: 460};
const REEL = {w: 470, h: 270, cols: [40, 570], rows: [380, 680, 980], hubY: 270, engineY: 1300, engineX: 540, engineSide: 60};

function Bars({at}: {at: number}) {
  const t = useT();
  return <div style={{display: 'flex', alignItems: 'flex-end', gap: 14, height: 84}}>
    {[0.45, 0.7, 0.5, 0.92, 0.62, 0.8, 0.55].map((h, i) => <span key={i} style={{flex: 1, height: 84 * h * ramp(t, at + i * 0.08, at + 0.6 + i * 0.08), borderRadius: 6,
      background: i === 3 ? C.pink : `${C.violet}88`}} />)}
  </div>;
}

function Journeys({at}: {at: number}) {
  const t = useT();
  return <div style={{display: 'grid', gap: 10}}>
    {[['Onboarding', C.green, '✓'], ['Checkout', C.amber, '! 2 issues'], ['Cancel a booking', C.green, '✓']].map(([name, color, mark], i) =>
      <div key={name} style={{display: 'flex', justifyContent: 'space-between', fontSize: 20, ...enter(t, at + 0.2 + i * 0.3, 10, 0.3)}}>
        <span style={{color: C.soft}}>{name}</span><span style={{color, fontWeight: 700}}>{mark}</span>
      </div>)}
  </div>;
}

function Code({at}: {at: number}) {
  const t = useT();
  const line = Math.min(3, Math.floor(Math.max(0, t - at) * 3) % 4);
  return <div style={{fontFamily: MONO, fontSize: 17, lineHeight: 1.62}}>
    {['auth/session.ts    reviewed', 'api/bookings.rs    reviewed', 'db/indexes         1 missing', 'tests/e2e          running'].map((l, i) =>
      <div key={l} style={{whiteSpace: 'pre', color: i === 2 ? C.amber : C.soft, background: i === line ? `${C.violet}26` : 'transparent', borderRadius: 5, padding: '0 8px', ...enter(t, at + i * 0.18, 8, 0.25)}}>{l}</div>)}
  </div>;
}

function Scores({at}: {at: number}) {
  const t = useT();
  return <div style={{display: 'grid', gap: 12}}>
    {[['Accuracy', 0.86, C.green], ['Grounding', 0.64, C.amber], ['Safety', 0.93, C.green]].map(([name, v, color], i) =>
      <div key={name} style={{display: 'grid', gridTemplateColumns: '130px 1fr', alignItems: 'center', gap: 14, fontSize: 19, color: C.soft}}>
        {name}<span style={{height: 12, borderRadius: 6, background: C.line}}>
          <span style={{display: 'block', height: 12, borderRadius: 6, background: color as string, width: `${(v as number) * 100 * ramp(t, at + i * 0.2, at + 1.2 + i * 0.2)}%`}} />
        </span>
      </div>)}
  </div>;
}

function Scan({at}: {at: number}) {
  const t = useT();
  const sweep = ((t - at) * 0.9) % 1;
  return <div style={{position: 'relative', height: 92, display: 'flex', flexWrap: 'wrap', gap: 9, alignContent: 'flex-start'}}>
    {['auth', 'secrets', 'headers', 'access rules', 'inputs', 'dependencies', 'rate limits'].map((name, i) =>
      <Chip key={name} color={name === 'access rules' ? C.red : C.green} style={{fontSize: 16, ...enter(t, at + 0.15 + i * 0.16, 8, 0.25)}}>{name}</Chip>)}
    {t > at ? <span style={{position: 'absolute', top: 0, bottom: 0, left: `${sweep * 100}%`, width: 3, background: C.pink, boxShadow: `0 0 18px ${C.pink}`}} /> : null}
  </div>;
}

function Spark({at}: {at: number}) {
  const t = useT();
  const points = Array.from({length: 30}, (_, i) => `${i * 16},${66 - random(`p${i}`) * 34 - (i > 21 ? (i - 21) * 4 : 0)}`).join(' ');
  return <div>
    <svg width="100%" height="66" viewBox="0 0 470 66"><polyline points={points} fill="none" stroke={C.violet} strokeWidth="4" strokeDasharray="900" strokeDashoffset={900 * (1 - ramp(t, at, at + 1.6))} /></svg>
    <div style={{fontFamily: MONO, fontSize: 17, color: C.soft}}>p95 420 ms · ceiling found at load</div>
  </div>;
}

// Screen order follows the storyboard; `at` is when the voiceover names the agent's job.
const AGENTS: {name: string; job: string; at: number; view: (at: number) => ReactNode}[] = [
  {name: 'MARKET AGENT', job: 'Challenges assumptions', at: 39.4, view: (at) => <Bars at={at} />},
  {name: 'PRODUCT AGENT', job: 'Walks user journeys', at: 37.5, view: (at) => <Journeys at={at} />},
  {name: 'ENGINEERING AGENT', job: 'Inspects the code', at: 41.3, view: (at) => <Code at={at} />},
  {name: 'SECURITY AGENT', job: 'Uncovers risks', at: 44.9, view: (at) => <Scan at={at} />},
  {name: 'AI EVALUATION AGENT', job: 'Evaluates model answers', at: 43.1, view: (at) => <Scores at={at} />},
  {name: 'PERFORMANCE AGENT', job: 'Measures readiness', at: 46.5, view: (at) => <Spark at={at} />},
];

export function Agents() {
  const t = useT();
  const reel = useReel();
  const L = reel ? REEL : LANDSCAPE;
  const {w: W, h: H} = L;
  const finale = ramp(t, 48.6, 49.4);
  const slots = AGENTS.map((agent, i) => ({...agent, x: L.cols[i % L.cols.length], y: L.rows[Math.floor(i / L.cols.length)]}));
  const evidence = slots.reduce((sum, a) => sum + Math.floor(Math.max(0, Math.min(t - a.at - 0.4, 6)) * 5), 0);
  const engine = {x: L.engineX, y: L.engineY};
  const hub = {x: L.engineX, y: L.hubY};
  return <AbsoluteFill style={{fontFamily: SANS, color: C.text}}>
    <svg width={reel ? 1080 : 1920} height={reel ? 1920 : 1080} style={{position: 'absolute'}}>
      {slots.map((a, i) => {
        const cx = a.x + W / 2;
        // The reel runs its wires down the gap between the two columns.
        const edge = a.x < hub.x ? a.x + W : a.x;
        const down = reel ? `M${hub.x - 6} ${hub.y + 34} V${a.y + 90} H${edge}`
          : `M${hub.x} ${hub.y + 34} C${hub.x} ${a.y - 30} ${cx} ${hub.y + 50} ${cx} ${a.y}`;
        const up = reel ? `M${edge} ${a.y + 180} H${engine.x + 6} V${engine.y}`
          : `M${cx} ${a.y + H} C${cx} ${engine.y - 10} ${engine.x} ${a.y + H + 20} ${engine.x} ${engine.y}`;
        const active = t >= a.at;
        const drawn = ramp(t, 33 + i * 0.12, 33.9 + i * 0.12);
        return <g key={a.name} fill="none">
          <path d={down} stroke={active ? C.pink : C.lineStrong} strokeWidth="2.5" opacity={drawn * 0.7} pathLength="1" strokeDasharray="1" strokeDashoffset={1 - drawn} />
          <path d={up} stroke={active ? C.green : C.line} strokeWidth="2" opacity={drawn * 0.45} />
          {active ? <>
            <path d={down} stroke="#fff" strokeWidth="6" strokeLinecap="round" pathLength="1" strokeDasharray="0.04 0.96" strokeDashoffset={-((t - a.at) * 0.8 % 1)} />
            <path d={up} stroke={C.green} strokeWidth="8" strokeLinecap="round" pathLength="1" strokeDasharray="0.02 0.31" strokeDashoffset={-((t - a.at) * 0.45)} opacity={ramp(t, a.at + 0.5, a.at + 0.9)} />
          </> : null}
        </g>;
      })}
    </svg>

    <div style={{position: 'absolute', left: 0, right: 0, top: L.hubY - 38, display: 'flex', justifyContent: 'center', opacity: 1 - finale}}>
      <Card glow={C.pink} style={{padding: '18px 44px', fontSize: 34, fontWeight: 800, letterSpacing: '0.04em', display: 'flex', gap: 18, alignItems: 'center', ...enter(t, 32.3)}}>
        <span style={{width: 18, height: 18, borderRadius: 9, background: C.pink, boxShadow: `0 0 ${14 + 10 * Math.sin(t * 6)}px ${C.pink}`}} />
        ORCHESTRATOR
      </Card>
    </div>

    <div style={{opacity: 1 - 0.55 * finale, filter: finale ? `blur(${3 * finale}px)` : undefined}}>
      {slots.map((a, i) => {
        const active = t >= a.at;
        const p = pop(t, 33.2 + i * 0.18);
        const punch = active ? 1 + 0.07 * Math.max(0, 1 - (t - a.at) / 0.5) : 1;
        return <Card key={a.name} glow={active ? C.pink : undefined} style={{position: 'absolute', left: a.x, top: a.y, width: W, height: H, padding: reel ? '22px 20px' : '18px 24px', boxSizing: 'border-box',
          opacity: Math.min(1, p), transform: `translateY(${(1 - p) * 60}px) scale(${punch})`}}>
          <div style={{display: 'flex', justifyContent: 'space-between', alignItems: 'center'}}>
            <div>
              <div style={{fontSize: 25, fontWeight: 800, letterSpacing: '0.02em'}}>{a.name}.</div>
              <div style={{fontSize: 18, color: C.soft, marginTop: 3}}>{a.job}</div>
            </div>
            <Chip color={active ? (t > a.at + 2.8 ? C.green : C.pink) : C.muted} style={{fontSize: 15}}>{active ? (t > a.at + 2.8 ? 'evidence sent' : 'running') : 'standby'}</Chip>
          </div>
          <div style={{marginTop: 18, opacity: active ? 1 : 0.16}}>{a.view(active ? a.at : 1000)}</div>
          {!active ? <div style={{position: 'absolute', left: 24, right: 24, top: reel ? 116 : 108, height: 84, borderRadius: 10, background: `repeating-linear-gradient(90deg, ${C.line} 0 60px, transparent 60px 78px)`, opacity: 0.6}} /> : null}
        </Card>;
      })}
    </div>

    <div style={{position: 'absolute', left: L.engineSide, right: L.engineSide, top: engine.y, ...enter(t, 33.8)}}>
      <Card glow={evidence > 0 ? C.green : undefined} style={{padding: '20px 40px', display: 'flex', justifyContent: 'space-between', alignItems: 'center'}}>
        <span style={{fontSize: 30, fontWeight: 800}}>SHARED VALIDATION ENGINE</span>
        <span style={{fontSize: 24, color: C.soft}}><b style={{fontSize: 38, color: C.green, fontVariantNumeric: 'tabular-nums'}}>{evidence}</b> evidence items</span>
      </Card>
    </div>

    <div style={{position: 'absolute', left: 0, right: 0, top: reel ? 200 : 70, opacity: finale, padding: reel ? '0 40px' : 0}}>
      <Words text="ONE INTELLIGENT VALIDATION ECOSYSTEM." at={48.8} size={72} accent={['VALIDATION']} />
    </div>
    <Illustrative />
  </AbsoluteFill>;
}
