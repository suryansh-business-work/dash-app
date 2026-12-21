// She stays in charge: approvals are hers, and so are the accounts.
import {C, Card, Cursor, enter, pop, SANS, Shot, useT, Words} from '../../../video-1/src/kit';
import {CONTROL, CTA, L, w} from '../time';
import {Asha, Tick} from '../ui';

function Approvals() {
  const t = useT();
  const rows: [string, string, number][] = [
    ['The scope', 'What gets built', w(14, 'scope')],
    ['The release', 'What goes live', w(14, 'release')],
    ['A risky step', 'Send the offer to 240 customers', w(14, 'risky')],
  ];
  return <Shot from={CONTROL} to={L[15] - 0.25} zoom={0.02}>
    <div style={{position: 'absolute', top: 140, left: 0, right: 0}}>
      <Words text="You stay in charge." at={w(14, 'you')} size={80} step={0.14} accent={['You']} />
    </div>
    <div style={{position: 'absolute', left: 410, top: 320, width: 1100, display: 'flex', flexDirection: 'column', gap: 24}}>
      {rows.map(([title, text, at], i) => <Card key={title} glow={t >= at ? C.green : undefined} style={{height: 140, padding: '0 40px', display: 'flex', alignItems: 'center', gap: 30, ...enter(t, CONTROL + 0.3 + i * 0.15)}}>
        <Tick on={at + 0.15} size={52} />
        <div style={{flex: 1}}>
          <div style={{fontSize: 38, fontWeight: 800}}>{title}</div>
          <div style={{fontSize: 26, color: C.soft, marginTop: 6}}>{text}</div>
        </div>
        <span style={{padding: '14px 0', borderRadius: 999, fontSize: 28, fontWeight: 800, width: 220, textAlign: 'center',
          background: t >= at ? '#14382a' : C.crimson, color: t >= at ? C.green : C.text}}>{t >= at ? 'Approved' : 'Approve'}</span>
      </Card>)}
    </div>
    <Cursor stops={[[CONTROL + 0.5, 1600, 900], ...rows.map(([, , at], i): [number, number, number] => [at, 1380, 385 + i * 164])]} clicks={rows.map(([, , at]) => at)} />
  </Shot>;
}

function Accounts() {
  const t = useT();
  const yours = w(15, 'name');
  const invoice = w(15, 'invoice');
  return <Shot from={L[15] - 0.25} to={CTA} zoom={0.02}>
    <div style={{position: 'absolute', top: 160, left: 0, right: 0}}>
      <Words text="Every paid account is in your name." at={L[15]} size={72} accent={['your']} />
    </div>
    <div style={{position: 'absolute', left: 110, right: 110, top: 350, display: 'grid', gridTemplateColumns: 'repeat(5, 1fr)', gap: 24}}>
      {['Domain', 'Server', 'Google Play', 'App Store', 'Payments'].map((name, i) => <Card key={name} glow={t >= yours ? C.pink : undefined}
        style={{padding: '36px 20px', height: 250, textAlign: 'center', ...enter(t, L[15] - 0.1 + i * 0.12)}}>
        <div style={{fontSize: 32, fontWeight: 800}}>{name}</div>
        <div style={{marginTop: 24, transform: `scale(${pop(t, yours + i * 0.1)})`}}><Asha size={84} /></div>
        <div style={{fontSize: 23, color: C.soft, marginTop: 14, opacity: t >= yours + i * 0.1 ? 1 : 0}}>Owner: you</div>
      </Card>)}
    </div>
    <div style={{position: 'absolute', top: 690, left: 0, right: 0, display: 'flex', justifyContent: 'center', ...enter(t, invoice - 0.2)}}>
      <Card glow={C.green} style={{padding: '30px 50px', fontFamily: SANS, fontSize: 40, fontWeight: 700}}>Every invoice comes to you.</Card>
    </div>
  </Shot>;
}

export const Control = () => <>
  <Approvals />
  <Accounts />
</>;
