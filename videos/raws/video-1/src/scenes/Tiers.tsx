// 63–78s: the three levels, one transition each, then all three together.
import type {ReactNode} from 'react';
import {AbsoluteFill, random} from 'remotion';
import {C, Card, Center, Chip, enter, Illustrative, pop, ramp, SANS, Shot, useReel, useT, Window, Words} from '../kit';

function Title({number, name, at, color, size = 88}: {number: string; name: string; at: number; color: string; size?: number}) {
  const t = useT();
  const reel = useReel();
  return <div style={{position: 'absolute', left: reel ? 70 : 130, top: reel ? 210 : 130, width: reel ? 940 : 760}}>
    <div style={{fontSize: reel ? 170 : 190, fontWeight: 900, lineHeight: 1, color: 'transparent', WebkitTextStroke: `3px ${color}`, ...enter(t, at, 80)}}>{number}</div>
    <Words text={name} at={at + 0.2} size={size} step={0.1} style={{justifyContent: 'flex-start', textAlign: 'left', marginTop: 18}} />
    <div style={{width: 260 * ramp(t, at + 0.4, at + 1.1), height: 7, borderRadius: 4, background: color, marginTop: 28}} />
  </div>;
}

const Points = ({items, at, color}: {items: string[]; at: number; color: string}) => {
  const t = useT();
  const reel = useReel();
  return <div style={{position: 'absolute', left: reel ? 74 : 134, top: reel ? 590 : 640, display: 'grid', gap: 22}}>
    {items.map((item, i) => <div key={item} style={{display: 'flex', gap: 18, alignItems: 'center', fontSize: 34, fontWeight: 600, ...enter(t, at + i * 0.25)}}>
      <span style={{color}}>✓</span>{item}
    </div>)}
  </div>;
};

/** 01: a product drops into a scanning engine and findings come out. */
function Validate() {
  const t = useT();
  const reel = useReel();
  const inside = ramp(t, 63.4, 64.3);
  return <>
    <div style={{position: 'absolute', left: reel ? 200 : 1020, top: reel ? 700 : 170}}>
      <svg width="680" height="680" style={{position: 'absolute'}}>
        {[320, 270, 220].map((r, i) => <circle key={r} cx="340" cy="340" r={r} fill="none" stroke={i === 1 ? C.violet : C.pink} strokeWidth={i === 0 ? 4 : 2}
          strokeDasharray={`${40 + i * 60} ${24 + i * 10}`} opacity={0.75 - i * 0.18} transform={`rotate(${t * (i % 2 ? -40 : 26)} 340 340)`} />)}
      </svg>
      <Window title="your product" style={{position: 'absolute', left: 170, top: 210 - (1 - inside) * 420, width: 340, height: 260, opacity: inside}}>
        <div style={{padding: 22, display: 'grid', gap: 14}}>
          <span style={{height: 70, borderRadius: 12, background: `linear-gradient(120deg, ${C.violet}, ${C.crimson})`}} />
          <span style={{height: 13, width: 240, borderRadius: 7, background: C.lineStrong}} />
          <span style={{height: 13, width: 180, borderRadius: 7, background: C.lineStrong}} />
        </div>
        <span style={{position: 'absolute', left: 0, right: 0, top: 50 + ((t * 180) % 200), height: 3, background: C.green, boxShadow: `0 0 20px ${C.green}`}} />
      </Window>
      {[['2 high risks', C.red, -90, 110], ['5 improvements', C.amber, 520, 180], ['Journeys tested', C.green, -70, 520]].map(([label, color, x, y], i) =>
        <div key={label} style={{position: 'absolute', left: x as number, top: y as number, transform: `scale(${pop(t, 64.4 + i * 0.3)})`}}>
          <Card glow={color as string} style={{padding: '18px 28px', fontSize: 28, fontWeight: 700, whiteSpace: 'nowrap'}}>{label}</Card>
        </div>)}
      <Card glow={C.green} style={{position: 'absolute', left: 150, top: 620, width: 380, padding: '18px 28px', ...enter(t, 65.2)}}>
        <div style={{fontSize: 19, color: C.muted, fontWeight: 600}}>ASSESSMENT</div>
        <div style={{fontSize: 30, fontWeight: 800}}>Fix before launch</div>
      </Card>
    </div>
    <Title number="01" name="VALIDATE" at={63.05} color={C.pink} />
    <Points items={['Findings', 'Risk assessment']} at={64.3} color={C.pink} />
  </>;
}

/** 02: a controlled release to real users, with feedback and analytics. */
function Prove() {
  const t = useT();
  const reel = useReel();
  const grow = ramp(t, 66.9, 69.4);
  return <>
    <Window title="pilot release — real users" style={{position: 'absolute', left: reel ? 90 : 890, top: reel ? 760 : 150, width: 900, height: 430, ...enter(t, 66.6, 80)}} glow={C.violet}>
      <div style={{padding: 30}}>
        <div style={{display: 'flex', gap: 14}}><Chip color={C.violet}>Controlled rollout</Chip><Chip color={C.green}>Analytics live</Chip></div>
        <svg width="840" height="270" style={{marginTop: 20}}>
          {Array.from({length: 14}, (_, i) => {
            const h = (40 + i * 13 + random(`g${i}`) * 34) * ramp(t, 66.8 + i * 0.09, 67.6 + i * 0.09);
            return <rect key={i} x={i * 60} y={260 - h} width="42" height={h} rx="7" fill={`${C.violet}77`} />;
          })}
          <path d="M20 240 C200 230 280 190 420 170 S640 90 820 30" fill="none" stroke={C.green} strokeWidth="6" strokeDasharray="1000" strokeDashoffset={1000 * (1 - grow)} />
        </svg>
      </div>
    </Window>
    {[['“Booking took me under a minute.”', 'Pilot user', reel ? 90 : 890, reel ? 1220 : 620, 67.4], ['“I could not find where to cancel.”', 'Pilot user', reel ? 550 : 1350, reel ? 1260 : 680, 68]].map(([quote, who, x, y, at]) =>
      <Card key={quote} style={{position: 'absolute', left: x as number, top: y as number, width: 440, padding: '24px 30px', ...enter(t, at as number, 60)}}>
        <div style={{fontSize: 28, fontWeight: 600, lineHeight: 1.35}}>{quote}</div>
        <div style={{fontSize: 19, color: C.muted, marginTop: 10}}>{who}</div>
      </Card>)}
    <Title number="02" name="PROVE &amp; LAUNCH" at={66.45} color={C.violet} size={74} />
    <Points items={['Real customer feedback', 'Product analytics']} at={67.6} color={C.violet} />
    <Illustrative />
  </>;
}

/** 03: architecture, security, monitoring and a continuous loop. */
function Enterprise() {
  const t = useT();
  const reel = useReel();
  const [cx, cy] = reel ? [540, 1030] : [1330, 500];
  const nodes: [string, number, number, number][] = [['Architecture', cx, cy - 310, 70.2], ['Security', cx + 330, cy, 70.7], ['Monitoring', cx, cy + 310, 71.2], ['Continuous validation', cx - (reel ? 310 : 330), cy, 71.7]];
  const spin = (t * 0.22) % 1;
  return <>
    <svg width={reel ? 1080 : 1920} height={reel ? 1920 : 1080} style={{position: 'absolute'}} fill="none">
      <ellipse cx={cx} cy={cy} rx="330" ry="310" stroke={C.lineStrong} strokeWidth="3" />
      <ellipse cx={cx} cy={cy} rx="330" ry="310" stroke={C.green} strokeWidth="8" strokeLinecap="round" pathLength="1" strokeDasharray="0.12 0.88" strokeDashoffset={-spin} opacity={ramp(t, 70.4, 71)} />
      {nodes.map(([name, x, y, at]) => <line key={name} x1={cx} y1={cy} x2={cx + (x - cx) * ramp(t, at - 0.2, at + 0.3)} y2={cy + (y - cy) * ramp(t, at - 0.2, at + 0.3)} stroke={C.green} strokeWidth="2" opacity="0.45" />)}
    </svg>
    <div style={{position: 'absolute', left: cx, top: cy, transform: `translate(-50%, -50%) scale(${pop(t, 70)})`}}>
      <svg width="190" height="220" viewBox="0 0 24 28" style={{filter: `drop-shadow(0 0 30px ${C.green}88)`}}>
        <path d="M12 1l10 4v8c0 7-4.500 11.500-10 14C6.500 24.500 2 20 2 13V5z" fill={C.card} stroke={C.green} strokeWidth="1.2" />
        <path d="M7 13.500l3.500 3.500L17 10" fill="none" stroke={C.green} strokeWidth="2.2" strokeLinecap="round" />
      </svg>
    </div>
    {nodes.map(([name, x, y, at]) => <div key={name} style={{position: 'absolute', left: x, top: y, transform: `translate(-50%, -50%) scale(${pop(t, at)})`}}>
      <Card glow={C.green} style={{padding: '22px 34px', fontSize: 28, fontWeight: 700, whiteSpace: 'nowrap'}}>{name}</Card>
    </div>)}
    <Title number="03" name="ENTERPRISE ASSURANCE" at={69.95} color={C.green} />
  </>;
}

function Column({number, name, color, at, children}: {number: string; name: string; color: string; at: number; children: ReactNode}) {
  const t = useT();
  const reel = useReel();
  const p = pop(t, at);
  if (reel) {
    return <Card glow={color} style={{width: 960, height: 280, padding: '36px 44px', boxSizing: 'border-box', display: 'flex', gap: 40, alignItems: 'center', opacity: Math.min(1, p), transform: `translateY(${(1 - p) * 120}px)`}}>
      <div style={{fontSize: 104, fontWeight: 900, color, width: 150}}>{number}</div>
      <div style={{flex: 1}}>
        <div style={{fontSize: 46, fontWeight: 800, letterSpacing: '-0.02em', lineHeight: 1.1}}>{name}</div>
        <div style={{fontSize: 32, color: C.soft, lineHeight: 1.4, marginTop: 14}}>{children}</div>
      </div>
    </Card>;
  }
  return <Card glow={color} style={{width: 520, height: 470, padding: 44, boxSizing: 'border-box', opacity: Math.min(1, p), transform: `translateY(${(1 - p) * 120}px)`}}>
    <div style={{fontSize: 92, fontWeight: 900, color}}>{number}</div>
    <div style={{fontSize: 44, fontWeight: 800, letterSpacing: '-0.02em', lineHeight: 1.1, minHeight: 100, marginTop: 6}}>{name}</div>
    <div style={{fontSize: 29, color: C.soft, lineHeight: 1.5, marginTop: 22}}>{children}</div>
  </Card>;
}

export function Tiers() {
  const reel = useReel();
  return <AbsoluteFill style={{fontFamily: SANS, color: C.text}}>
    <Shot from={63} to={66.4} zoom={0.03}><Validate /></Shot>
    <Shot from={66.4} to={69.9} zoom={0.03}><Prove /></Shot>
    <Shot from={69.9} to={74.4} zoom={0.03}><Enterprise /></Shot>
    <Shot from={74.4} to={78} zoom={0.04}>
      <div style={{position: 'absolute', left: 0, right: 0, top: reel ? 220 : 130, padding: reel ? '0 60px' : 0}}>
        <Words text="ONE PARTNER. EVERY STAGE OF PRODUCT CONFIDENCE." at={74.5} size={60} step={0.09} />
      </div>
      <Center style={{flexDirection: reel ? 'column' : 'row', gap: reel ? 30 : 44, paddingTop: 60}}>
        <Column number="01" name="VALIDATE" color={C.pink} at={74.6}>Findings and assessment.</Column>
        <Column number="02" name="PROVE & LAUNCH" color={C.violet} at={74.8}>Real users, feedback and analytics.</Column>
        <Column number="03" name="ENTERPRISE ASSURANCE" color={C.green} at={75}>Architecture, security, monitoring and continuous validation.</Column>
      </Center>
    </Shot>
  </AbsoluteFill>;
}
