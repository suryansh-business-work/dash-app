// The thirty days: a calendar that fills, what Asha does in each stretch, and the app taking shape on a phone.
import {interpolate} from 'remotion';
import type {ReactNode} from 'react';
import {C, Card, Chip, Cursor, enter, pop, SANS, Shot, useT} from '../../../video-1/src/kit';
import {BUILD, L, RUN, w} from '../time';
import {Asha, Bubble, Tick} from '../ui';

const PHASES = [
  {line: 6, from: 1, to: 9, color: C.violet, title: 'Scope and screen designs', gets: 'Screens you can see', you: 'Approve the scope, review the screens'},
  {line: 7, from: 10, to: 17, color: C.pink, title: 'Agents build, engineers review', gets: 'A working build on your phone', you: 'Try it and leave comments'},
  {line: 8, from: 18, to: 26, color: C.amber, title: 'Connections and testing', gets: 'Integrations and test reports', you: 'Share account access, final review'},
  {line: 9, from: 27, to: 30, color: C.green, title: 'Live, and sent to the stores', gets: 'A live web app and store submissions', you: 'Approve the release'},
];

const PRODUCTS = [['Chocolate truffle', '₹650', '#6b3a2a'], ['Eggless vanilla', '₹550', '#c9a24f'], ['Cupcakes, box of 6', '₹300', '#b0486a']];

function Phone({phase}: {phase: number}) {
  const t = useT();
  const tap = w(7, 'try');
  const bar = (width: number | string, height: number) =>
    <div style={{width, height, borderRadius: 10, border: `2px dashed ${C.lineStrong}`, background: '#1a1820'}} />;
  let screen: ReactNode;
  if (phase === 0) {
    screen = <div style={{padding: 26, display: 'flex', flexDirection: 'column', gap: 18}}>
      {[bar('60%', 40), bar('100%', 120), bar('100%', 100), bar('100%', 100), bar('100%', 100), bar('100%', 62)].map((b, i) =>
        <div key={i} style={enter(t, L[6] + i * 0.35, 18)}>{b}</div>)}
    </div>;
  } else {
    screen = <div style={{padding: 24, fontFamily: SANS}}>
      <div style={{fontSize: 30, fontWeight: 800}}>Asha’s Bakery</div>
      <div style={{fontSize: 18, color: C.soft, marginTop: 4}}>Fresh cakes, ready when you are</div>
      {PRODUCTS.map(([name, price, color], i) => <div key={name} style={{display: 'flex', alignItems: 'center', gap: 16, marginTop: 16, padding: 14, borderRadius: 16,
        background: C.raised, ...enter(t, L[7] - 0.2 + i * 0.2, 16)}}>
        <span style={{width: 66, height: 66, borderRadius: 14, background: color, flex: 'none'}} />
        <span style={{fontSize: 21, fontWeight: 600, flex: 1}}>{name}<div style={{fontSize: 19, color: C.pink, marginTop: 4}}>{price}</div></span>
        <span style={{width: 36, height: 36, borderRadius: 18, background: C.crimson, display: 'grid', placeItems: 'center', fontSize: 24, flex: 'none'}}>+</span>
      </div>)}
      <div style={{marginTop: 22, padding: '18px 0', borderRadius: 999, background: C.crimson, textAlign: 'center', fontSize: 24, fontWeight: 800,
        transform: `scale(${t >= tap && t < tap + 0.3 ? 0.95 : 1})`}}>{t >= tap ? 'Order placed ✓' : 'Order now'}</div>
    </div>;
  }
  return <div style={{position: 'absolute', left: 1240, top: 140, width: 390, height: 730, borderRadius: 54, border: '10px solid #2f2b38', background: C.page,
    overflow: 'hidden', color: C.text, boxShadow: '0 40px 90px rgba(0,0,0,0.6)', ...enter(t, BUILD + 0.1)}}>
    <div style={{width: 130, height: 28, borderRadius: '0 0 18px 18px', background: '#2f2b38', margin: '0 auto 16px'}} />
    {screen}
    {phase === 0 ? <div style={{position: 'absolute', bottom: 30, left: 0, right: 0, display: 'flex', justifyContent: 'center', ...enter(t, w(6, 'how'))}}>
      <Chip color={C.violet}>Screen design</Chip>
    </div> : null}
  </div>;
}

export function Build() {
  const t = useT();
  const index = PHASES.reduce((found, p, i) => (t >= L[p.line] - 0.3 ? i : found), 0);
  const phase = PHASES[index];
  const since = index ? L[phase.line] - 0.3 : BUILD;
  const day = interpolate(t,
    [L[6], L[7] - 0.8, L[7], L[8] - 0.8, L[8], L[9] - 0.8, L[9], w(9, 'thirty') + 1.2],
    [0, 9, 9, 17, 17, 26, 26, 30],
    {extrapolateLeft: 'clamp', extrapolateRight: 'clamp'});
  return <Shot from={BUILD} to={RUN} zoom={0.02}>
    <div key={index} style={{position: 'absolute', left: 140, top: 140, fontFamily: SANS, color: C.text, ...enter(t, since, 24, 0.4)}}>
      <Chip color={phase.color} style={{fontSize: 26}}>Days {phase.from}–{phase.to}</Chip>
      <div style={{fontSize: 62, fontWeight: 800, letterSpacing: '-0.035em', marginTop: 16}}>{phase.title}</div>
    </div>
    <div style={{position: 'absolute', left: 140, top: 320, width: 1060, display: 'grid', gridTemplateColumns: 'repeat(10, 1fr)', gap: 12, ...enter(t, BUILD + 0.2)}}>
      {Array.from({length: 30}, (_, i) => {
        const n = i + 1;
        const p = PHASES.find((x) => n <= x.to)!;
        const done = day >= n - 0.05;
        return <div key={n} style={{height: 84, borderRadius: 14, display: 'grid', placeItems: 'center', fontFamily: SANS, fontSize: 28, fontWeight: 700,
          color: done ? C.text : C.muted, background: done ? `${p.color}33` : '#17151c', border: `2px solid ${done ? p.color : C.line}`}}>{n}</div>;
      })}
    </div>
    <div style={{position: 'absolute', left: 140, top: 640, width: 1060, display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 20}}>
      <Card key={`gets-${index}`} style={{padding: '24px 30px', height: 150, ...enter(t, since + 0.2)}}>
        <div style={{fontSize: 21, color: C.muted, fontWeight: 700}}>YOU GET</div>
        <div style={{fontSize: 30, fontWeight: 700, marginTop: 10, lineHeight: 1.3}}>{phase.gets}</div>
      </Card>
      <Card key={`you-${index}`} glow={phase.color} style={{padding: '24px 30px', height: 150, display: 'flex', gap: 20, alignItems: 'center', ...enter(t, since + 0.45)}}>
        <Asha size={78} />
        <div style={{flex: 1}}>
          <div style={{fontSize: 21, color: C.muted, fontWeight: 700}}>YOU DO</div>
          <div style={{fontSize: 28, fontWeight: 700, marginTop: 8, lineHeight: 1.3}}>{phase.you}</div>
        </div>
      </Card>
    </div>
    <div style={{position: 'absolute', left: 140, top: 820, fontFamily: SANS, fontSize: 20, color: C.muted}}>
      30 days applies to a signed-off PRD. App Store and Google Play review time is extra.
    </div>
    <Phone phase={index} />
    {index === 1 ? <>
      <div style={{position: 'absolute', left: 1668, top: 640, width: 230, display: 'flex', flexDirection: 'column'}}>
        <Bubble at={w(7, 'phone') + 0.2} mine style={{fontSize: 23}}>Make the photos bigger, please.</Bubble>
      </div>
      <Cursor stops={[[w(7, 'you') - 0.2, 1780, 880], [w(7, 'try'), 1440, 620], [RUN, 1450, 630]]} clicks={[w(7, 'try')]} />
    </> : null}
    {index === 2 ? <div style={{position: 'absolute', left: 1668, top: 260, display: 'flex', flexDirection: 'column', gap: 20}}>
      {([['Sign-in', w(8, 'connections')], ['Payments', w(8, 'your')], ['Messages', w(8, 'added')], ['Tests passed', w(8, 'tested')]] as [string, number][]).map(([name, at]) =>
        <div key={name} style={{display: 'flex', alignItems: 'center', gap: 14, padding: '16px 20px', borderRadius: 999, background: C.raised, border: `1.5px solid ${C.lineStrong}`,
          color: C.text, fontFamily: SANS, fontSize: 23, fontWeight: 700, whiteSpace: 'nowrap', transform: `scale(${pop(t, at)})`}}>
          <Tick on={at + 0.15} size={28} />{name}
        </div>)}
    </div> : null}
    {index === 3 ? <div style={{position: 'absolute', left: 1668, top: 260, display: 'flex', flexDirection: 'column', gap: 22}}>
      {([['Web app', 'Live', C.green, w(9, 'live')], ['Google Play', 'In review', C.amber, w(9, 'Android')], ['App Store', 'In review', C.amber, w(9, 'iPhone')]] as [string, string, string, number][]).map(([name, state, color, at]) =>
        <Card key={name} glow={color} style={{padding: '22px 22px', width: 226, opacity: Math.min(1, pop(t, at)), transform: `translateX(${(1 - pop(t, at)) * 40}px)`}}>
          <div style={{fontSize: 24, color: C.soft}}>{name}</div>
          <div style={{fontSize: 34, fontWeight: 800, color, marginTop: 4}}>{state}</div>
        </Card>)}
    </div> : null}
  </Shot>;
}
