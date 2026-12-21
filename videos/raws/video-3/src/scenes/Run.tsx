// After launch: the portals she switches on, a WhatsApp agent, and a question to her own AI.
import {C, Card, Chip, enter, MONO, pop, SANS, Shot, useT, Window, Words} from '../../../video-1/src/kit';
import {CONTROL, L, RUN, w} from '../time';
import {Asha, Bubble, Tick, Typed} from '../ui';

const PORTALS: [string, string, boolean][] = [
  ['CRM', 'Customers and follow-ups', true], ['Finance', 'Bills and payments', true], ['Marketing', 'Offers and campaigns', true], ['Agents', 'WhatsApp answers', true],
  ['Support', 'Tickets and chat', false], ['Online shop', 'Stock and orders', false], ['Bookings', 'Classes and slots', false], ['HR', 'Staff and leave', false],
];

function Switches() {
  const t = useT();
  const on = w(10, 'switch');
  return <Shot from={RUN} to={L[11] - 0.25} zoom={0.02}>
    <div style={{position: 'absolute', top: 150, left: 0, right: 0}}>
      <Words text="One place to run the business." at={L[10]} size={72} accent={['One']} />
    </div>
    <div style={{position: 'absolute', left: 140, right: 140, top: 340, display: 'grid', gridTemplateColumns: 'repeat(4, 1fr)', gap: 26}}>
      {PORTALS.map(([name, does, pick], i) => {
        const at = on + (i % 4) * 0.28;
        const lit = pick && t >= at;
        return <Card key={name} glow={lit ? C.pink : undefined} style={{padding: '34px 34px', height: 210, ...enter(t, RUN + 0.15 + i * 0.07)}}>
          <div style={{display: 'flex', justifyContent: 'space-between', alignItems: 'center'}}>
            <span style={{fontSize: 40, fontWeight: 800, color: lit ? C.text : C.muted}}>{name}</span>
            <span style={{width: 70, height: 38, borderRadius: 19, background: lit ? C.crimson : C.line, position: 'relative', flex: 'none'}}>
              <span style={{position: 'absolute', top: 4, left: 4 + (lit ? 32 * Math.min(1, pop(t, at)) : 0), width: 30, height: 30, borderRadius: 15, background: '#fff'}} />
            </span>
          </div>
          <div style={{fontSize: 27, color: lit ? C.soft : C.muted, marginTop: 22}}>{does}</div>
        </Card>;
      })}
    </div>
  </Shot>;
}

function Three() {
  const t = useT();
  const cards: {name: string; line: string; at: number; color: string; rows: [string, string, string][]}[] = [
    {name: 'CRM', line: 'Customers and follow-ups', at: w(11, 'Customers'), color: C.pink, rows: [
      ['Green Leaf Bistro', 'Call today', C.amber], ['Ria Sharma', 'Repeat customer', C.green], ['Neel Events', 'Send quote', C.violet]]},
    {name: 'Finance', line: 'Bills', at: w(11, 'Bills'), color: C.amber, rows: [
      ['INV-041 · ₹9,600', 'Overdue', C.red], ['INV-042 · ₹1,250', 'Due Friday', C.amber], ['INV-043 · ₹2,100', 'Paid', C.green]]},
    {name: 'Marketing', line: 'Offers', at: w(11, 'Offers'), color: C.violet, rows: [
      ['Festive box offer', 'Ready to send', C.violet], ['Audience', '240 customers', C.soft], ['Coupon', 'SWEET10', C.green]]},
  ];
  return <Shot from={L[11] - 0.25} to={L[12] - 0.25} zoom={0.02}>
    <div style={{position: 'absolute', left: 140, top: 200, display: 'flex', gap: 40}}>
      {cards.map((c, i) => <Card key={c.name} glow={t >= c.at && t < (cards[i + 1]?.at ?? L[12]) ? c.color : undefined}
        style={{width: 520, height: 640, ...enter(t, L[11] - 0.2 + i * 0.1)}}>
        <div style={{padding: '30px 34px', borderBottom: `1px solid ${C.line}`}}>
          <div style={{fontSize: 46, fontWeight: 800, color: c.color}}>{c.name}</div>
          <div style={{fontSize: 26, color: C.soft, marginTop: 6}}>{c.line}</div>
        </div>
        <div style={{padding: 26, display: 'flex', flexDirection: 'column', gap: 18}}>
          {c.rows.map(([a, b, color], k) => <div key={a} style={{padding: '22px 24px', borderRadius: 14, background: C.raised, ...enter(t, c.at + k * 0.18, 16)}}>
            <div style={{fontSize: 29, fontWeight: 700}}>{a}</div>
            <div style={{fontSize: 24, color, marginTop: 8}}>{b}</div>
          </div>)}
        </div>
      </Card>)}
    </div>
  </Shot>;
}

function WhatsApp() {
  const t = useT();
  const hand = w(12, 'hands');
  return <Shot from={L[12] - 0.25} to={L[13] - 0.2} zoom={0.02}>
    <Window title="WhatsApp · Asha’s Bakery" style={{position: 'absolute', left: 500, top: 130, width: 920, height: 750}}>
      <div style={{display: 'flex', flexDirection: 'column', gap: 16, padding: 34}}>
        <Bubble at={L[12] - 0.1}>Do you have an eggless cake?</Bubble>
        <Bubble at={L[12] + 0.5} mine>Yes, eggless vanilla, ₹550. Shall I book one?</Bubble>
        <Bubble at={L[12] + 1.3}>Can you make a three-tier wedding cake?</Bubble>
        <Bubble at={L[12] + 2.1} mine>Let me get Asha for that.</Bubble>
        {t >= hand ? <div style={{alignSelf: 'center', marginTop: 16, transform: `scale(${pop(t, hand)})`}}>
          <Chip color={C.amber} style={{fontSize: 25, padding: '12px 24px'}}>Handed over to your team</Chip>
        </div> : null}
      </div>
    </Window>
    <div style={{position: 'absolute', left: 150, width: 300, top: 390, textAlign: 'center', fontFamily: SANS, color: C.text, ...enter(t, hand + 0.3)}}>
      <Asha size={200} />
      <div style={{fontSize: 26, color: C.soft, marginTop: 14}}>Asha takes over</div>
    </div>
  </Shot>;
}

function Ask() {
  const t = useT();
  const ask = w(13, 'who');
  const answer = L[13] + 2.6;
  return <Shot from={L[13] - 0.2} to={CONTROL} zoom={0.02}>
    <Window title="Your AI app · connected to Asha’s Finance portal over MCP" style={{position: 'absolute', left: 360, top: 160, width: 1200, height: 690}}>
      <div style={{display: 'flex', flexDirection: 'column', gap: 24, padding: 44}}>
        <div style={{alignSelf: 'flex-end', padding: '18px 28px', borderRadius: 22, background: '#4a1630', fontSize: 36, minHeight: 45}}>
          <Typed text="Who has not paid yet?" from={ask - 0.4} to={ask + 1.1} />
        </div>
        {t >= ask + 1.3 ? <div style={{fontFamily: MONO, fontSize: 22, color: C.muted, display: 'flex', alignItems: 'center', gap: 12}}>
          <Tick on={answer - 0.3} size={26} />Read unpaid invoices from Finance
        </div> : null}
        <Bubble at={answer} style={{fontSize: 34, maxWidth: '100%', padding: '28px 34px'}}>
          Two invoices are unpaid:
          <div style={{display: 'flex', justifyContent: 'space-between', gap: 60, marginTop: 22}}><span>Green Leaf Bistro · ₹9,600</span><span style={{color: C.red}}>overdue</span></div>
          <div style={{display: 'flex', justifyContent: 'space-between', gap: 60, marginTop: 14}}><span>Ria Sharma · ₹1,250</span><span style={{color: C.amber}}>due Friday</span></div>
        </Bubble>
      </div>
    </Window>
  </Shot>;
}

export const Run = () => <>
  <Switches />
  <Three />
  <WhatsApp />
  <Ask />
</>;
