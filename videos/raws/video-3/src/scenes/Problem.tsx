// Who Asha is and what goes wrong today.
import {C, Card, enter, pop, ramp, SANS, Shot, useT, Words} from '../../../video-1/src/kit';
import {IDEA, L, w} from '../time';
import {Asha, Bubble} from '../ui';

const head = (title: string, color: string) =>
  <div style={{padding: '22px 30px', fontSize: 32, fontWeight: 800, borderBottom: `1px solid ${C.line}`, color}}>{title}</div>;

export function Problem() {
  const t = useT();
  const orders = w(1, 'Orders');
  const accounts = w(1, 'accounts');
  const follow = w(1, 'follow-ups');
  const ask = L[2] - 0.1;
  const up = ramp(t, L[1] - 0.4, L[1] + 0.3);
  const back = ramp(t, ask, ask + 0.6);
  const size = 340 - 200 * up + 110 * back;
  const top = 200 - 70 * up + 70 * back;
  const card = (at: number) => {
    const e = enter(t, at);
    return {...e, opacity: (e.opacity as number) * (1 - back), width: 520, height: 500};
  };
  return <Shot from={0} to={IDEA} zoom={0.02}>
    <div style={{position: 'absolute', left: 960 - size / 2, top, transform: `scale(${0.9 + 0.1 * pop(t, 0.1)})`}}><Asha size={size} /></div>
    <div style={{position: 'absolute', top: 580, left: 0, right: 0, opacity: 1 - up}}>
      <Words text="Meet Asha." at={0.5} size={110} step={0.3} />
      <div style={{textAlign: 'center', fontFamily: SANS, fontSize: 40, color: C.soft, marginTop: 22, ...enter(t, 1.7)}}>She runs a bakery.</div>
    </div>
    <div style={{position: 'absolute', left: 140, top: 320, display: 'flex', gap: 40}}>
      <Card style={card(orders)}>
        {head('Orders on WhatsApp', C.green)}
        <div style={{display: 'flex', flexDirection: 'column', gap: 16, padding: 30}}>
          <Bubble at={orders + 0.2}>2 kg chocolate cake, Saturday?</Bubble>
          <Bubble at={orders + 0.6}>Is my order ready?</Bubble>
          <Bubble at={orders + 1.0}>Please send the bill</Bubble>
          <Bubble at={orders + 1.4}>Hello?? Anyone there?</Bubble>
        </div>
      </Card>
      <Card style={card(accounts)}>
        {head('Accounts in a notebook', C.amber)}
        <div style={{margin: 30, fontSize: 30, fontFamily: SANS}}>
          {[['Green Leaf Bistro', '₹9,600 ??'], ['Ria Sharma', 'paid?'], ['Flour, 25 kg', '₹1,100'], ['Friday total', '— —']].map(([a, b], i) =>
            <div key={a} style={{display: 'flex', justifyContent: 'space-between', padding: '22px 4px', borderBottom: `2px solid ${C.lineStrong}`, ...enter(t, accounts + 0.2 + i * 0.25, 14)}}>
              <span>{a}</span><span style={{color: b.includes('?') ? C.amber : C.soft}}>{b}</span>
            </div>)}
        </div>
      </Card>
      <Card style={card(follow)}>
        {head('Follow-ups', C.red)}
        <div style={{padding: 30, display: 'flex', flexDirection: 'column', gap: 22}}>
          {[['Call the caterer back', '6 days late'], ['Send wedding cake quote', '3 days late'], ['Ask for the pending payment', 'forgotten']].map(([a, b], i) =>
            <div key={a} style={{padding: '22px 24px', borderRadius: 14, background: '#2b1b22', ...enter(t, follow + 0.15 + i * 0.3, 14)}}>
              <div style={{fontSize: 27, fontWeight: 600}}>{a}</div>
              <div style={{fontSize: 23, color: C.red, marginTop: 6}}>{b}</div>
            </div>)}
        </div>
      </Card>
    </div>
    <div style={{position: 'absolute', top: 500, left: 0, right: 0}}>
      <Words text="She wants her own app." at={w(2, 'She')} size={76} step={0.16} />
      <Words text="But where does she start?" at={w(2, 'But')} size={104} step={0.12} accent={['start']} style={{marginTop: 34}} />
    </div>
  </Shot>;
}
