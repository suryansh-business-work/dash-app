// The rules an AI app works under (portals/mcp/README.md), then the sign-off.
import {C, Card, Center, enter, LogoMark, MONO, SANS, Shot, useT, Wordmark, Words} from '../../../video-1/src/kit';

const RULES: [string, string, number][] = [
  ['Works as you', 'Never more access than the person who connected it.', 126.8],
  ['One organization', 'A connection is made for one organization and one portal.', 129],
  ['Read only by default', 'Changing data is switched on by you, on the consent screen.', 130.6],
  ['Asks before deleting', 'A delete is refused until you have said yes.', 132.2],
  ['Every call logged', 'Who, which app, which tool, when. Kept for 180 days.', 133.7],
  ['Your rules', 'Owners and admins only at first. 1,000 calls an hour.', 135.2],
];

export function Safety() {
  const t = useT();
  return <Shot from={126.2} to={138}>
    <div style={{position: 'absolute', top: 130, left: 0, right: 0}}>
      <Words text="Your AI, inside your rules." at={126.4} size={72} accent={['rules']} />
    </div>
    <div style={{position: 'absolute', left: 120, right: 120, top: 330, display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 28}}>
      {RULES.map(([title, text, at]) => <Card key={title} glow={t >= at && t < at + 1.8 ? C.green : undefined} style={{padding: '44px 38px', height: 230, ...enter(t, at)}}>
        <div style={{fontSize: 40, fontWeight: 800}}>{title}</div>
        <div style={{fontSize: 28, color: C.soft, marginTop: 16, lineHeight: 1.45}}>{text}</div>
      </Card>)}
    </div>
  </Shot>;
}

export function Outro() {
  const t = useT();
  return <Shot from={138} to={149} zoom={0.03}>
    <Center style={{flexDirection: 'column', gap: 40}}>
      <div style={{display: 'flex', alignItems: 'center', gap: 30}}>
        <LogoMark width={230} at={138.2} />
        <Wordmark size={112} />
      </div>
      <Words text="Your business, ready for your AI." at={139.2} size={64} accent={['AI']} />
      <div style={{fontFamily: SANS, fontSize: 30, color: C.soft, ...enter(t, 141.4)}}>27 portals · one sign-in · MCP in every one</div>
      <div style={{fontFamily: MONO, fontSize: 40, color: C.text, padding: '20px 46px', borderRadius: 999, border: `2px solid ${C.pink}`, ...enter(t, 143)}}>dashapp.cloud</div>
    </Center>
  </Shot>;
}
