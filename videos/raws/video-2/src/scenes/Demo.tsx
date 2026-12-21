// Four questions, the MCP tool each one runs, and what changes in the portal. Tool names and arguments are those of
// engine/src/mcp.rs; the business and its records are made up.
import type {ReactNode} from 'react';
import {C, Card, Chip, enter, MONO, ramp, SANS, Shot, useT, Window} from '../../../video-1/src/kit';
import {Illustration} from './Connect';

const Bubble = ({at, mine, children}: {at: number; mine?: boolean; children: ReactNode}) => {
  const t = useT();
  if (t < at) return null;
  return <div style={{alignSelf: mine ? 'flex-end' : 'flex-start', maxWidth: 800, padding: '18px 26px', borderRadius: 18, fontSize: 28, lineHeight: 1.45,
    background: mine ? C.crimson : C.raised, border: mine ? undefined : `1px solid ${C.line}`, ...enter(t, at, 20, 0.4)}}>{children}</div>;
};

function Tool({at, name, args, result, color = C.violet}: {at: number; name: string; args: string[]; result?: string; color?: string}) {
  const t = useT();
  if (t < at) return null;
  return <div style={{borderRadius: 16, border: `1.5px solid ${color}77`, background: `${color}14`, padding: '16px 24px', fontFamily: MONO, fontSize: 21, ...enter(t, at, 20, 0.4)}}>
    <div style={{display: 'flex', justifyContent: 'space-between', alignItems: 'center'}}>
      <span style={{color, fontWeight: 600, fontSize: 24}}>{name}</span>
      <span style={{color: C.muted, fontFamily: SANS, fontSize: 19}}>{result ?? (t < at + 0.8 ? 'running…' : 'done')}</span>
    </div>
    {args.map((line, i) => <div key={line} style={{color: C.soft, marginTop: 5, opacity: ramp(t, at + 0.15 + i * 0.12, at + 0.4 + i * 0.12)}}>{line}</div>)}
  </div>;
}

const LEADS: [string, string, string, string][] = [
  ['Neha Kapoor', 'Copper Kettle Café', '₹1,20,000', 'high'],
  ['Arjun Mehta', 'The Daily Grind', '₹64,000', 'medium'],
  ['Fatima Ali', 'Harbour Café', '₹96,000', 'high'],
];

const Row = ({cells, lit, gone, widths = [1.2, 1.4, 1, 0.7]}: {cells: string[]; lit?: string; gone?: boolean; widths?: number[]}) =>
  <div style={{display: 'grid', gridTemplateColumns: widths.map((w) => `${w}fr`).join(' '), gap: 10, padding: '17px 22px', fontSize: 21,
    borderBottom: `1px solid ${C.line}`, background: lit ? `${lit}26` : undefined, opacity: gone ? 0.35 : 1,
    boxShadow: lit ? `inset 4px 0 0 ${lit}` : undefined}}>
    {cells.map((cell, i) => <span key={i} style={{color: i ? C.soft : C.text, fontWeight: i ? 500 : 700, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis'}}>{cell}</span>)}
  </div>;

const Heading = ({children, badge}: {children: string; badge?: ReactNode}) =>
  <div style={{display: 'flex', alignItems: 'center', justifyContent: 'space-between', padding: '20px 22px 14px', fontSize: 30, fontWeight: 800}}>{children}{badge}</div>;

/** The portal beside the chat: what the calls read and change. */
function PortalPanel() {
  const t = useT();
  const marketing = t >= 119.6;
  const reading = t >= 99.6 && t < 103.8;
  const deleting = t >= 115.8 && t < 119.6;
  const reminded = t >= 109.4;
  return <Window title={marketing ? 'marketing.dashapp.cloud · Campaigns' : 'crm.dashapp.cloud · Leads'} style={{position: 'absolute', left: 1090, top: 130, width: 770, height: 790}}>
    {marketing ? <div style={enter(t, 119.6)}>
      <Heading>Campaigns</Heading>
      <Row widths={[2.2, 0.9, 0.9]} cells={['Diwali hamper pre-orders', 'WhatsApp', 'active']} />
      <Row widths={[2.2, 0.9, 0.9]} cells={['Sourdough weekend', 'Social', 'scheduled']} />
      <Row widths={[2.2, 0.9, 0.9]} cells={['Monthly wholesale newsletter', 'Email', 'completed']} />
      {t >= 122.6 ? <div style={enter(t, 122.6, 24, 0.4)}><Row lit={C.green} widths={[2.2, 0.9, 0.9]} cells={['Wholesale offer for new leads', 'Email', 'planned']} /></div> : null}
      {t >= 123.4 ? <div style={{padding: 22, ...enter(t, 123.4)}}><Chip color={C.green}>Draft only · nothing was sent</Chip></div> : null}
    </div> : <div>
      <Heading badge={<Chip color={C.violet}>{t >= 92.6 ? 'AI connected' : ''}</Chip>}>Leads</Heading>
      {LEADS.map((lead, i) => <Row key={lead[0]} cells={lead} lit={reading && t >= 99.8 + i * 0.25 ? C.violet : i === 0 && t >= 104.4 && t < 113 ? C.pink : undefined} />)}
      <Row cells={['Dev Patel', 'Green Leaf Bistro', '₹58,000', 'medium']} />
      <Row cells={['Vikram Joshi', 'Campus Canteen Co', '₹3,10,000', 'high']} />
      <Row cells={['Zoya Khan', 'Book & Bean', '₹22,000', 'low']} lit={deleting ? C.red : undefined} />
      <Heading>Reminders</Heading>
      <Row widths={[2.2, 1, 1]} cells={['Send the price list to Sunrise Hotels', 'Ravi Iyer', 'pending']} />
      {reminded ? <div style={enter(t, 109.4, 24, 0.4)}><Row widths={[2.2, 1, 1]} lit={C.green} cells={['Call Neha Kapoor', 'Ravi Iyer', 'tomorrow']} /></div> : null}
    </div>}
  </Window>;
}

const Exchange = ({from, to, children}: {from: number; to: number; children: ReactNode}) =>
  <Shot from={from} to={to} zoom={0}>
    <div style={{position: 'absolute', left: 90, top: 236, width: 900, display: 'flex', flexDirection: 'column', gap: 24, fontFamily: SANS, color: C.text}}>{children}</div>
  </Shot>;

export function Demo() {
  const t = useT();
  const connector = t >= 119.6 ? 'dashapp-marketing' : 'dashapp-crm';
  return <>
    <Card style={{position: 'absolute', left: 60, top: 130, width: 970, height: 790}} />
    <div style={{position: 'absolute', left: 90, top: 156, display: 'flex', alignItems: 'center', gap: 16, fontFamily: SANS, color: C.text, fontSize: 26, fontWeight: 700}}>
      Your AI app <Chip color={C.green}>● {connector} on</Chip>
    </div>
    <PortalPanel />
    <Exchange from={92.6} to={103.6}>
      <Bubble at={93.6} mine>Show me this week’s new leads.</Bubble>
      <Tool at={98.1} name="list_records" args={['org: "north-star"', 'module: "leads"', 'filters: { "stage": "new" }']} />
      <Bubble at={100}>
        3 new leads, ₹2,80,000 in all:<br />
        <b>Neha Kapoor</b>, Copper Kettle Café · high<br />
        <b>Fatima Ali</b>, Harbour Café · high<br />
        <b>Arjun Mehta</b>, The Daily Grind · medium
      </Bubble>
    </Exchange>
    <Exchange from={103.6} to={112.8}>
      <Bubble at={103.9} mine>Remind Ravi to call Neha tomorrow.</Bubble>
      <Tool at={107.5} name="create_record" args={['module: "reminders"', 'values: { "title": "Call Neha Kapoor",', '  "assignedTo": "ravi.iyer@…", "dueAt": "tomorrow 11:00" }', 'reason: "Follow up with a new lead."']} />
      <Bubble at={109.5}>Done. Ravi has a reminder for tomorrow at 11:00.</Bubble>
    </Exchange>
    <Exchange from={112.8} to={119.4}>
      <Bubble at={113.1} mine>Delete the lost lead.</Bubble>
      <Tool at={115.9} color={C.red} name="delete_record" result="needs your yes" args={['module: "leads"', 'record: Zoya Khan · Book & Bean']} />
      <Bubble at={117.2}>This removes <b>Zoya Khan</b> (Book & Bean). Should I delete it?</Bubble>
    </Exchange>
    <Exchange from={119.4} to={126.2}>
      <Bubble at={119.7} mine>Draft a campaign for those new leads.</Bubble>
      <Tool at={121.4} name="create_record" args={['module: "campaigns"   (dashapp-marketing)', 'values: { "name": "Wholesale offer for new leads",', '  "channel": "email", "status": "planned" }', 'reason: "Draft for this week’s new leads."']} />
      <Bubble at={123}>The draft is in Marketing. Nothing is sent until you say so.</Bubble>
    </Exchange>
    <Illustration />
  </>;
}
