// Step one: the idea in her words, then a plan that says what is in and what is not, then her sign-off.
import {C, Card, Chip, enter, pop, ramp, SANS, Shot, useT} from '../../../video-1/src/kit';
import {BUILD, IDEA, L, w} from '../time';
import {Asha, Tick, Typed} from '../ui';

const IN = ['Customers order cakes in the app', 'Online payment', 'A message when the order is ready', 'A screen for Asha to manage orders'];
const OUT = ['Live delivery tracking', 'Loyalty points'];

export function Plan() {
  const t = useT();
  const side = ramp(t, L[4] - 0.5, L[4] + 0.3);
  const built = w(4, 'what');
  const not = w(4, 'not');
  const signed = w(5, 'sign');
  const starts = w(5, 'thirty');
  const stamp = pop(t, signed + 0.3, 10);
  return <Shot from={IDEA} to={BUILD} zoom={0.02}>
    <Card style={{position: 'absolute', left: 560 - 420 * side, top: 170, width: 800, height: 520, padding: 44, ...enter(t, IDEA + 0.1)}}>
      <div style={{display: 'flex', alignItems: 'center', gap: 20}}>
        <Asha size={92} />
        <div style={{flex: 1}}>
          <Chip>Step 1</Chip>
          <div style={{fontSize: 40, fontWeight: 800, marginTop: 8}}>Your idea, in your words</div>
        </div>
      </div>
      <div style={{marginTop: 36, padding: '30px 34px', height: 270, borderRadius: 16, border: `2px solid ${C.lineStrong}`, background: '#0f0e13',
        fontSize: 38, lineHeight: 1.5}}>
        <Typed text="“I want customers to order cakes in my app, pay online, and get a message when the cake is ready.”" from={w(3, 'Tell')} to={L[4] - 0.3} />
      </div>
    </Card>
    <Card glow={t >= signed + 0.3 ? C.green : undefined} style={{position: 'absolute', left: 980, top: 170, width: 800, height: 700, ...enter(t, L[4] - 0.1, 80)}}>
      <div style={{padding: '30px 44px', borderBottom: `1px solid ${C.line}`, fontSize: 40, fontWeight: 800}}>The plan <span style={{color: C.muted, fontWeight: 500}}>(your PRD)</span></div>
      <div style={{padding: '28px 44px', fontSize: 31}}>
        <div style={{color: C.green, fontWeight: 700, fontSize: 26, ...enter(t, built - 0.2, 12)}}>We will build</div>
        {IN.map((item, i) => <div key={item} style={{display: 'flex', alignItems: 'center', gap: 18, marginTop: 22, ...enter(t, built + i * 0.25, 14)}}>
          <Tick on={built + 0.2 + i * 0.25} />{item}
        </div>)}
        <div style={{color: C.amber, fontWeight: 700, fontSize: 26, marginTop: 40, ...enter(t, not - 0.2, 12)}}>Not in this release</div>
        {OUT.map((item, i) => <div key={item} style={{display: 'flex', alignItems: 'center', gap: 18, marginTop: 22, color: C.soft, ...enter(t, not + i * 0.3, 14)}}>
          <span style={{width: 30, textAlign: 'center', color: C.amber, fontWeight: 900}}>✕</span>{item}
        </div>)}
      </div>
      {t >= signed + 0.3 ? <div style={{position: 'absolute', right: 42, bottom: 44, padding: '14px 30px', border: `6px solid ${C.green}`, borderRadius: 14,
        color: C.green, fontFamily: SANS, fontSize: 46, fontWeight: 900, letterSpacing: '0.06em', textAlign: 'center',
        transform: `rotate(-9deg) scale(${2 - stamp})`, opacity: Math.min(1, stamp * 1.6)}}>
        SIGNED OFF<div style={{fontSize: 22, fontWeight: 600, letterSpacing: 0}}>by Asha</div>
      </div> : null}
    </Card>
    <Card glow={C.pink} style={{position: 'absolute', left: 140, top: 720, width: 800, padding: '30px 44px', display: 'flex', alignItems: 'center', gap: 28, ...enter(t, starts - 0.1)}}>
      <div style={{fontSize: 80, fontWeight: 900, color: C.pink, lineHeight: 1}}>Day 1</div>
      <div style={{fontSize: 30, color: C.soft}}>of 30 starts now,<br />after your sign-off.</div>
    </Card>
  </Shot>;
}
