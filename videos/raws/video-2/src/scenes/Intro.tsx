// Scattered tools that fold into one platform, then the 27 portals in five groups.
import {Easing, random} from 'remotion';
import {C, Card, Center, enter, LogoMark, pop, ramp, SANS, Shot, useT, Wordmark, Words} from '../../../video-1/src/kit';
import {GROUPS} from '../portals';

const TOOLS = ['Lead spreadsheet', 'Email tool', 'Ad manager', 'Invoicing app', 'Helpdesk', 'HR sheets', 'Booking app',
  'Shop admin', 'Contract folder', 'Time tracker', 'Chat inbox', 'Analytics tab'];

export function Intro() {
  const t = useT();
  const gather = ramp(t, 4.2, 6.2, Easing.inOut(Easing.cubic));
  return <>
    <Shot from={0} to={9.2} zoom={0.04}>
      {TOOLS.map((name, i) => {
        const a = (i / TOOLS.length) * Math.PI * 2;
        const x = 960 + Math.cos(a) * (660 + 90 * random(`r${i}`)) + Math.sin(t * 0.9 + i) * 14;
        const y = 500 + Math.sin(a) * (330 + 60 * random(`q${i}`)) + Math.cos(t * 0.8 + i) * 12;
        const p = pop(t, 0.3 + i * 0.16);
        return <Card key={name} style={{position: 'absolute', left: x + (960 - x) * gather - 130, top: y + (500 - y) * gather - 38,
          width: 260, padding: '22px 0', textAlign: 'center', fontSize: 24, fontWeight: 600, color: C.soft,
          transform: `scale(${p * (1 - 0.75 * gather)}) rotate(${(random(`a${i}`) - 0.5) * 10 * (1 - gather)}deg)`,
          opacity: p * (1 - ramp(t, 5.5, 6.2))}}>{name}</Card>;
      })}
      {t < 4 ? <Center><Words text="A dozen tools. None of them talk." at={1.1} size={72} style={{width: 900}} /></Center> : null}
      {t >= 5.6 ? <Center style={{flexDirection: 'column', gap: 38}}>
        <div style={{display: 'flex', alignItems: 'center', gap: 28, ...enter(t, 5.7)}}>
          <LogoMark width={190} at={5.7} />
          <Wordmark size={96} />
        </div>
        <Words text="One platform. Your AI works inside it." at={6.4} size={56} accent={['AI']} />
      </Center> : null}
    </Shot>
  </>;
}

export function Overview() {
  const t = useT();
  const count = Math.round(27 * ramp(t, 9.4, 11, Easing.out(Easing.cubic)));
  return <Shot from={9.2} to={17.2}>
    <Center style={{flexDirection: 'column'}}>
      <div style={{display: 'flex', alignItems: 'baseline', gap: 34, fontFamily: SANS, color: C.text}}>
        <span style={{fontSize: 250, fontWeight: 900, letterSpacing: '-0.06em', color: C.pink, fontVariantNumeric: 'tabular-nums'}}>{count}</span>
        <span style={{fontSize: 110, fontWeight: 800, letterSpacing: '-0.045em'}}>portals</span>
      </div>
      <div style={{display: 'flex', gap: 22, marginTop: 10}}>
        {GROUPS.map((group, i) => <Card key={group.name} glow={group.color} style={{padding: '22px 34px', textAlign: 'center', ...enter(t, 10.6 + i * 0.22)}}>
          <div style={{fontSize: 30, fontWeight: 700}}>{group.name}</div>
          <div style={{fontSize: 22, color: group.color, marginTop: 4}}>{group.portals.length} portals</div>
        </Card>)}
      </div>
      <div style={{display: 'flex', gap: 46, marginTop: 70, fontFamily: SANS, fontSize: 34, fontWeight: 600, color: C.soft}}>
        {['One sign-in', 'One organization', 'One set of permissions'].map((text, i) =>
          <span key={text} style={{display: 'flex', alignItems: 'center', gap: 14, ...enter(t, 12.5 + i * 0.95)}}>
            <span style={{width: 14, height: 14, borderRadius: 7, background: C.pink}} />{text}
          </span>)}
      </div>
    </Center>
  </Shot>;
}
