// 22–32s: agents switch on and connect, then the brand.
import {AbsoluteFill, Easing, useVideoConfig} from 'remotion';
import {C, Card, Center, Chip, enter, LogoMark, pop, ramp, SANS, Shot, useReel, useT, Wordmark, Words} from '../kit';

const NODES = ['Market', 'Product', 'Engineering', 'Security', 'AI Evaluation', 'Performance', 'Journeys', 'Reliability', 'Feedback', 'Code'];

function Network() {
  const t = useT();
  const reel = useReel();
  const {width, height} = useVideoConfig();
  const [cx, cy, rx, ry] = reel ? [540, 880, 425, 630] : [960, 510, 700, 370];
  const gather = ramp(t, 23.3, 24, Easing.in(Easing.cubic));
  const points = NODES.map((name, i) => {
    const a = (i / NODES.length) * Math.PI * 2 + (t - 22) * 0.35;
    const k = 1 - gather;
    return {name, x: cx + Math.cos(a) * rx * k, y: cy + Math.sin(a) * ry * k, at: 22.05 + i * 0.09};
  });
  return <AbsoluteFill>
    <svg width={width} height={height} style={{position: 'absolute'}}>
      {points.map((p, i) => {
        const next = points[(i + 3) % points.length];
        const grow = ramp(t, p.at + 0.2, p.at + 0.7);
        const pulse = (t * 1.6 + i * 0.13) % 1;
        return <g key={p.name} opacity={grow}>
          <line x1={p.x} y1={p.y} x2={p.x + (cx - p.x) * grow} y2={p.y + (cy - p.y) * grow} stroke={C.pink} strokeWidth="2" opacity="0.55" />
          <line x1={p.x} y1={p.y} x2={p.x + (next.x - p.x) * grow} y2={p.y + (next.y - p.y) * grow} stroke={C.violet} strokeWidth="1.5" opacity="0.3" />
          <circle cx={cx + (p.x - cx) * pulse} cy={cy + (p.y - cy) * pulse} r="6" fill={C.pink} />
        </g>;
      })}
      <circle cx={cx} cy={cy} r={30 + 26 * pop(t, 22.2) + 130 * gather} fill={C.crimson} opacity={0.5 + 0.4 * gather} />
    </svg>
    {points.map((p) => <div key={p.name} style={{position: 'absolute', left: p.x, top: p.y, transform: `translate(-50%, -50%) scale(${pop(t, p.at) * (1 - 0.7 * gather)})`}}>
      <Card style={{padding: '18px 30px', fontSize: 28, fontWeight: 700, whiteSpace: 'nowrap', display: 'flex', gap: 14, alignItems: 'center'}} glow={C.violet}>
        <span style={{width: 13, height: 13, borderRadius: 7, background: C.green, boxShadow: `0 0 14px ${C.green}`}} />{p.name}
      </Card>
    </div>)}
  </AbsoluteFill>;
}

export function Reveal() {
  const t = useT();
  const reel = useReel();
  const lift = ramp(t, 28.1, 28.9);
  const burst = ramp(t, 23.9, 24.9);
  return <AbsoluteFill style={{fontFamily: SANS, color: C.text}}>
    <Shot from={22} to={24}><Network /></Shot>
    <Shot from={24} to={32} zoom={0.03}>
      {burst < 1 ? <Center><div style={{width: 200 + burst * 2200, height: 200 + burst * 2200, borderRadius: '50%', border: `${8 * (1 - burst)}px solid ${C.pink}`, opacity: 1 - burst, flexShrink: 0}} /></Center> : null}
      <Center style={{transform: `translateY(${-(reel ? 330 : 190) * lift}px) scale(${1 - 0.18 * lift})`}}>
        <LogoMark width={420} at={24} />
        <div style={{display: 'flex', marginTop: 46, ...enter(t, 24.7)}}><Wordmark size={reel ? 128 : 138} /></div>
        <Words text="AI-NATIVE VALIDATION AS A SERVICE." at={25.5} size={46} weight={700} step={0.09} accent={['VALIDATION']} style={{marginTop: 30, letterSpacing: '0.06em', padding: reel ? '0 60px' : 0}} />
      </Center>
      {/* uncertainty becomes evidence */}
      <div style={{position: 'absolute', left: 0, right: 0, top: reel ? 1000 : 640, display: 'flex', flexWrap: 'wrap', justifyContent: 'center', gap: reel ? 30 : 34, padding: reel ? '0 40px' : 0}}>
        {[['Do users want it?', 'Demand signals'], ['Is the AI right?', 'Evaluation runs'], ['Is it secure?', 'Scan findings'], ['Will it hold?', 'Load results']].map(([q, a], i) => {
          const at = 28.4 + i * 0.18;
          const flip = ramp(t, 29.6 + i * 0.25, 30.1 + i * 0.25);
          const done = flip > 0.5;
          return <Card key={q} glow={done ? C.green : C.lineStrong} style={{width: reel ? 470 : 390, height: reel ? 190 : 170, padding: 28, ...enter(t, at),
            transform: `perspective(900px) rotateX(${(done ? 1 - flip : flip) * 180}deg)`}}>
            <Chip color={done ? C.green : C.amber}>{done ? '✓ Evidence' : '? Assumption'}</Chip>
            <div style={{fontSize: 32, fontWeight: 700, marginTop: 20}}>{done ? a : q}</div>
          </Card>;
        })}
      </div>
    </Shot>
  </AbsoluteFill>;
}
