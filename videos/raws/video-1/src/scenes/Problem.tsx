// 10–22s: each polished demo breaks as its question is asked.
import type {ReactNode} from 'react';
import {AbsoluteFill, random} from 'remotion';
import {C, Center, Chip, enter, MONO, pop, ramp, SANS, Shot, useReel, useT, Window, Words} from '../kit';

/** One failure: a window that looks healthy, then turns red at `breaks`, with a jolt. */
function Failure({at, breaks, title, label, verdict, children}: {
  at: number; breaks: number; title: string; label: string; verdict: string; children: (broken: boolean) => ReactNode;
}) {
  const t = useT();
  const reel = useReel();
  const broken = t >= breaks;
  const jolt = broken ? Math.max(0, 1 - (t - breaks) / 0.35) : 0;
  const dx = jolt * (random(`j${Math.floor(t * 30)}`) - 0.5) * 46;
  return <Center style={{paddingBottom: reel ? 200 : 60}}>
    <Words text={label} at={at + 0.05} size={reel ? 64 : 50} step={0.04} style={{marginBottom: reel ? 60 : 30, padding: reel ? '0 60px' : 0}} />
    <div style={{position: 'relative', transform: `translateX(${dx}px) perspective(1600px) rotateX(${4 - 4 * ramp(t, at, at + 1)}deg)`}}>
      {jolt > 0 ? <div style={{position: 'absolute', inset: 0, borderRadius: 20, border: `3px solid ${C.violet}`, transform: `translateX(${jolt * 22}px)`, opacity: jolt}} /> : null}
      <Window title={title} glow={broken ? C.red : C.green} style={{width: reel ? 960 : 1180, height: reel ? 860 : 570}}>{children(broken)}</Window>
      <div style={{position: 'absolute', right: -34, top: -26, transform: `scale(${pop(t, breaks, 11)}) rotate(4deg)`, background: C.red, color: '#1b0503',
        fontFamily: SANS, fontWeight: 800, fontSize: 30, padding: '16px 28px', borderRadius: 14, boxShadow: `0 0 50px ${C.red}88`}}>✕ {verdict}</div>
    </div>
  </Center>;
}

function Journey({broken, at}: {broken: boolean; at: number}) {
  const t = useT();
  const reel = useReel();
  const steps = ['Sign up', 'Choose slot', 'Pay', 'Confirmed'];
  return <div style={{display: 'flex', alignItems: 'center', justifyContent: 'center', flexDirection: reel ? 'column' : 'row', height: reel ? 800 : 500, gap: reel ? 12 : 18}}>
    {steps.map((step, i) => {
      const reached = t > at + 0.1 + i * 0.16;
      const failed = broken && i === 2;
      const dead = broken && i === 3;
      const color = failed ? C.red : dead || !reached ? C.lineStrong : C.green;
      return <div key={step} style={{display: 'flex', alignItems: 'center', flexDirection: reel ? 'column' : 'row', gap: reel ? 12 : 18}}>
        <div style={{width: reel ? 640 : 205, height: reel ? 150 : 190, borderRadius: 20, border: `3px solid ${color}`, background: `${color}14`, display: 'grid', placeContent: 'center', justifyItems: 'center', gap: reel ? 4 : 16, fontSize: reel ? 34 : 27, fontWeight: 600}}>
          <span style={{fontSize: 52, color}}>{failed ? '✕' : dead ? '—' : reached ? '✓' : '○'}</span>{step}
        </div>
        {i < 3 ? <span style={{width: reel ? 4 : 42, height: reel ? 22 : 4, background: broken && i >= 2 ? C.red : color}} /> : null}
      </div>;
    })}
  </div>;
}

function Retention({broken, breaks}: {broken: boolean; breaks: number}) {
  const t = useT();
  const reel = useReel();
  const fall = ramp(t, breaks - 0.3, breaks + 0.6);
  const color = broken ? C.red : C.green;
  const d = `M20 80 C200 70 320 90 430 ${90 + fall * 40} S640 ${70 + fall * 260} 760 ${80 + fall * 290} S980 ${50 + fall * 360} 1120 ${40 + fall * 390}`;
  return <div style={{padding: '30px 30px 0'}}>
    <div style={{display: 'flex', gap: 60, fontSize: 24, color: C.soft}}>
      {[['Sign-ups', '4,210'], ['Day-30 retention', broken ? '3%' : '61%'], ['Active today', broken ? '12' : '1,904']].map(([k, v]) =>
        <div key={k}>{k}<div style={{fontSize: 52, fontWeight: 800, color: k === 'Sign-ups' ? C.text : color}}>{v}</div></div>)}
    </div>
    <svg width={reel ? 900 : 1140} height={reel ? 620 : 360} viewBox="0 0 1140 440" preserveAspectRatio="none" style={{marginTop: reel ? 40 : 0}}>
      <path d={d} fill="none" stroke={color} strokeWidth="8" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
    </svg>
  </div>;
}

function Hallucination({broken, at}: {broken: boolean; at: number}) {
  const t = useT();
  const reel = useReel();
  const bubble = {borderRadius: 22, padding: '20px 28px', fontSize: reel ? 42 : 30, lineHeight: 1.4} as const;
  return <div style={{padding: 44, display: 'grid', gap: reel ? 60 : 26, paddingTop: reel ? 90 : 44}}>
    <div style={{...bubble, justifySelf: 'end', background: C.crimson, ...enter(t, at + 0.05)}}>What is your refund window?</div>
    <div style={{...bubble, justifySelf: 'start', background: broken ? `${C.red}26` : C.raised, border: `2px solid ${broken ? C.red : 'transparent'}`, ...enter(t, at + 0.25)}}>
      You have <b>90 days</b> for a full refund, no questions asked.
    </div>
    <div style={{display: 'flex', gap: 14, ...enter(t, at + 0.9)}}>
      <Chip color={broken ? C.red : C.soft}>Policy says: 7 days</Chip>
      <Chip color={broken ? C.red : C.soft}>Confident and wrong</Chip>
    </div>
  </div>;
}

function Security({broken, at}: {broken: boolean; at: number}) {
  const t = useT();
  const reel = useReel();
  const lines: [string, boolean][] = [['$ deploy --prod', false], ['✓ build passed', false], ['! API key found in client bundle', true],
    ['! /admin reachable without sign-in', true], ['! user records readable by any account', true]];
  return <div style={{padding: reel ? '80px 40px' : '34px 46px', fontFamily: MONO, fontSize: reel ? 35 : 31, lineHeight: reel ? 3.6 : 2.1}}>
    {lines.map(([line, bad], i) => <div key={line} style={{color: bad ? (broken ? C.red : C.amber) : C.green, ...enter(t, at + 0.1 + i * 0.16, 14, 0.25)}}>{line}</div>)}
  </div>;
}

function Load({broken, breaks, at}: {broken: boolean; breaks: number; at: number}) {
  const t = useT();
  const reel = useReel();
  return <div style={{padding: 30}}>
    <div style={{display: 'flex', justifyContent: 'space-between', fontSize: 28, color: C.soft}}>
      <span>Response time under real traffic</span><span style={{color: broken ? C.red : C.green, fontWeight: 800}}>{broken ? '14.8 s · 503' : '120 ms'}</span>
    </div>
    <div style={{display: 'flex', alignItems: 'flex-end', gap: 9, height: reel ? 660 : 400, marginTop: 26}}>
      {Array.from({length: 40}, (_, i) => {
        const spike = i > 22 ? ramp(t, breaks - 0.25 + (i - 22) * 0.02, breaks + 0.2 + (i - 22) * 0.02) : 0;
        const h = 60 + random(`h${i}`) * 40 + spike * (180 + random(`s${i}`) * 100);
        return <span key={i} style={{flex: 1, height: h * (reel ? 1.6 : 1) * ramp(t, at + i * 0.012, at + 0.3 + i * 0.012), borderRadius: 6, background: spike > 0.3 ? C.red : C.green}} />;
      })}
    </div>
  </div>;
}

export function Problem() {
  const t = useT();
  const reel = useReel();
  return <AbsoluteFill style={{fontFamily: SANS, color: C.text}}>
    <Shot from={10} to={12}>
      <Failure at={10} breaks={11} title="demo.yourapp.com — booking" label="THE DEMO WORKED. THE USER JOURNEY?" verdict="Journey broken">
        {(b) => <Journey broken={b} at={10} />}
      </Failure>
    </Shot>
    <Shot from={12} to={13.8}>
      <Failure at={12} breaks={12.8} title="analytics — after launch week" label="INTEREST IS NOT DEMAND" verdict="Users left">
        {(b) => <Retention broken={b} breaks={12.8} />}
      </Failure>
    </Shot>
    <Shot from={13.8} to={15.6}>
      <Failure at={13.8} breaks={14.6} title="assistant — customer chat" label="FLUENT IS NOT RELIABLE" verdict="Hallucinated">
        {(b) => <Hallucination broken={b} at={13.8} />}
      </Failure>
    </Shot>
    <Shot from={15.6} to={17.4}>
      <Failure at={15.6} breaks={16.4} title="terminal — production" label="SHIPPED IS NOT SECURE" verdict="Security alert">
        {(b) => <Security broken={b} at={15.6} />}
      </Failure>
    </Shot>
    <Shot from={17.4} to={19.3}>
      <Failure at={17.4} breaks={18.2} title="monitoring — live traffic" label="THEN THE REAL WORLD ARRIVES" verdict="Service down">
        {(b) => <Load broken={b} breaks={18.2} at={17.4} />}
      </Failure>
    </Shot>
    <Shot from={19.3} to={22} zoom={0.06}>
      <Center style={{gap: reel ? 60 : 46, padding: reel ? '0 60px' : '0 180px'}}>
        <Words text="A GREAT DEMO IS NOT PROOF." at={19.4} size={104} accent={['NOT', 'PROOF']} />
        <div style={{width: 320 * ramp(t, 20.3, 21), height: 6, borderRadius: 3, background: C.pink}} />
        <div style={{display: 'grid', gap: 10, marginTop: -6}}>
          <Words text="A WORKING PRODUCT IS NOT ALWAYS" at={20.4} size={reel ? 54 : 66} step={0.05} weight={700} />
          <Words text="A READY PRODUCT." at={20.7} size={reel ? 54 : 66} step={0.05} accent={['READY']} weight={700} />
        </div>
      </Center>
    </Shot>
  </AbsoluteFill>;
}
