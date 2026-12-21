// How an AI app gets in: the bridge, then the three steps. The consent screen uses the words of
// portals/mcp/web/src/Consent.tsx and the steps those of guides.ts.
import {interpolate} from 'remotion';
import {C, Card, Center, Chip, Cursor, enter, MONO, pop, ramp, SANS, Shot, useT, Window, Words} from '../../../video-1/src/kit';
import {GROUPS} from '../portals';

const APPS = ['Claude', 'ChatGPT', 'Cursor', 'VS Code', 'Gemini CLI'];
const ADDRESS = 'https://crm.dashapp.cloud/mcp';

export function Illustration() {
  return <div style={{position: 'absolute', right: 44, top: 44, fontFamily: SANS, fontSize: 19, color: C.muted}}>Illustrative walkthrough · sample data</div>;
}

export function Bridge() {
  const t = useT();
  const all = GROUPS.flatMap((group) => group.portals.map((portal) => ({...portal, color: group.color})));
  return <Shot from={66.2} to={73}>
    <div style={{position: 'absolute', top: 80, left: 0, right: 0}}>
      <Words text="Every portal speaks MCP." at={66.4} size={70} accent={['MCP']} />
      <div style={{textAlign: 'center', fontFamily: SANS, fontSize: 30, color: C.soft, marginTop: 12, ...enter(t, 68.4)}}>Model Context Protocol — the open standard AI apps use to call tools</div>
    </div>
    <svg width={1920} height={1080} style={{position: 'absolute'}}>
      {APPS.map((_, i) => {
        const y = 355 + i * 115;
        return <path key={i} d={`M 420 ${y} C 590 ${y}, 600 585, 760 585`} fill="none" stroke={C.pink} strokeWidth={3}
          strokeDasharray="10 12" strokeDashoffset={-t * 70} opacity={ramp(t, 67 + i * 0.12, 67.8 + i * 0.12) * 0.75} />;
      })}
      <path d="M 1010 585 L 1130 585" stroke={C.pink} strokeWidth={4} strokeDasharray="10 12" strokeDashoffset={-t * 70} opacity={ramp(t, 67.8, 68.4)} />
    </svg>
    {APPS.map((name, i) => <Card key={name} style={{position: 'absolute', left: 150, top: 312 + i * 115, width: 270, padding: '25px 0',
      textAlign: 'center', fontSize: 30, fontWeight: 700, ...enter(t, 66.6 + i * 0.12)}}>{name}</Card>)}
    <Card glow={C.pink} style={{position: 'absolute', left: 760, top: 500, width: 250, padding: '44px 0', textAlign: 'center', fontSize: 58, fontWeight: 900, transform: `scale(${pop(t, 67.4)})`}}>MCP</Card>
    <div style={{position: 'absolute', left: 1130, top: 320, width: 660, display: 'grid', gridTemplateColumns: 'repeat(3, 1fr)', gap: 10}}>
      {all.map((portal, i) => <div key={portal.id} style={{padding: '9px 0', textAlign: 'center', borderRadius: 10, fontFamily: SANS, fontSize: 19, fontWeight: 600,
        color: C.text, border: `1px solid ${portal.color}66`, background: `${portal.color}18`, ...enter(t, 68 + i * 0.05, 14, 0.4)}}>{portal.name}</div>)}
    </div>
    <div style={{position: 'absolute', left: 0, right: 0, bottom: 170, textAlign: 'center', fontFamily: MONO, fontSize: 34, color: C.text, ...enter(t, 70)}}>
      https://<span style={{color: C.pink}}>&lt;portal&gt;</span>.dashapp.cloud/mcp
    </div>
  </Shot>;
}

function Step({n, title, at}: {n: number; title: string; at: number}) {
  const t = useT();
  return <div style={{position: 'absolute', top: 76, left: 0, right: 0, display: 'flex', justifyContent: 'center', alignItems: 'center', gap: 22,
    fontFamily: SANS, color: C.text, ...enter(t, at)}}>
    <span style={{width: 66, height: 66, borderRadius: 33, background: C.crimson, display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 34, fontWeight: 800}}>{n}</span>
    <span style={{fontSize: 52, fontWeight: 800, letterSpacing: '-0.035em'}}>{title}</span>
  </div>;
}

const Field = ({label, children}: {label: string; children: React.ReactNode}) => <div style={{marginTop: 22}}>
  <div style={{fontSize: 20, color: C.muted, marginBottom: 8}}>{label}</div>
  <div style={{padding: '18px 22px', borderRadius: 12, border: `1.5px solid ${C.lineStrong}`, background: C.page, fontFamily: MONO, fontSize: 28, minHeight: 36}}>{children}</div>
</div>;

const Button = ({children, primary, lit}: {children: string; primary?: boolean; lit?: boolean}) =>
  <span style={{padding: '14px 34px', borderRadius: 12, fontSize: 24, fontWeight: 700, background: primary ? (lit ? C.pink : C.text) : 'transparent',
    color: primary ? C.page : C.soft, boxShadow: lit ? `0 0 34px ${C.pink}` : undefined}}>{children}</span>;

function CopyAddress() {
  const t = useT();
  const copied = t >= 75;
  return <Shot from={73} to={76.6}>
    <Step n={1} title="Copy the portal's address" at={73.1} />
    <Center>
      <Window title="mcp.dashapp.cloud · Connect an AI app" style={{width: 1100}}>
        <div style={{padding: '30px 44px 44px'}}>
          <div style={{fontSize: 34, fontWeight: 800}}>CRM</div>
          <div style={{fontSize: 22, color: C.soft, marginTop: 4}}>Leads, deals and contacts, with reminders and broadcasts.</div>
          <Field label="Address for your AI app">{ADDRESS}</Field>
          <div style={{marginTop: 26, display: 'flex', alignItems: 'center', gap: 22}}>
            <Button primary lit={copied}>Copy address</Button>
            {copied ? <Chip color={C.green}>Copied</Chip> : null}
          </div>
        </div>
      </Window>
    </Center>
    <Cursor stops={[[73.6, 1400, 940], [74.8, 560, 678]]} clicks={[75]} />
  </Shot>;
}

function typed(text: string, t: number, from: number, to: number) {
  return text.slice(0, Math.round(text.length * ramp(t, from, to, (x) => x)));
}

function AddConnector() {
  const t = useT();
  return <Shot from={76.6} to={82.6}>
    <Step n={2} title="Add a custom connector" at={76.7} />
    <Center>
      <Window title="Your AI app · Settings → Connectors" style={{width: 1100}}>
        <div style={{padding: '30px 44px 44px'}}>
          <div style={{fontSize: 34, fontWeight: 800}}>Add custom connector</div>
          <Field label="Name">{typed('dashapp-crm', t, 77.6, 78.6)}</Field>
          <Field label="Remote MCP server URL">{typed(ADDRESS, t, 79, 80.6)}</Field>
          <div style={{marginTop: 30, display: 'flex', justifyContent: 'flex-end', gap: 14}}>
            <Button>Cancel</Button>
            <Button primary lit={t >= 81.4}>Connect</Button>
          </div>
        </div>
      </Window>
    </Center>
    <Cursor stops={[[77, 1500, 960], [81.2, 1400, 728]]} clicks={[81.4]} />
  </Shot>;
}

function Consent() {
  const t = useT();
  const write = t >= 89.7;
  const allowed = t >= 91.6;
  const knob = interpolate(t, [89.7, 89.95], [0, 1], {extrapolateLeft: 'clamp', extrapolateRight: 'clamp'});
  return <Shot from={82.6} to={92.6} zoom={0.015}>
    <Step n={3} title="Sign in, check, and allow" at={82.7} />
    <Card style={{position: 'absolute', left: 480, top: 172, width: 960, padding: '30px 44px', fontSize: 21, ...enter(t, 82.9)}}>
      <div style={{fontSize: 34, fontWeight: 800}}>Let “Claude” work in CRM?</div>
      <div style={{display: 'flex', gap: 50, marginTop: 16, color: C.soft}}>
        <span>You are <b style={{color: C.text}}>Asha Rao</b></span>
        <span>The answer goes to <b style={{color: C.text}}>claude.ai</b></span>
      </div>
      <div style={{marginTop: 16, padding: '12px 18px', borderRadius: 10, background: `${C.amber}1c`, border: `1px solid ${C.amber}55`, color: C.amber, fontSize: 19}}>
        The app chose its name itself. Only go on if you just started this in an AI app you trust.
      </div>
      <div style={{marginTop: 18, color: C.muted}}>In which organization?</div>
      <div style={{marginTop: 8, display: 'flex', alignItems: 'center', gap: 14, fontSize: 24}}>
        <span style={{width: 24, height: 24, borderRadius: 12, border: `7px solid ${t >= 84.4 ? C.pink : C.lineStrong}`, boxSizing: 'border-box'}} />North Star Bakery
      </div>
      <div style={{marginTop: 18, fontWeight: 800, fontSize: 24}}>It may</div>
      <div style={{marginTop: 8, color: C.soft, lineHeight: 1.6}}>
        • See what you see in CRM, in this organization only.<br />
        {write ? <span style={{color: C.text}}>• Add and change what you may add and change there. It has to ask you before it deletes anything.</span> : <span>• Not change anything.</span>}
      </div>
      <div style={{marginTop: 16, display: 'flex', alignItems: 'center', gap: 16, fontSize: 23}}>
        <span style={{width: 64, height: 34, borderRadius: 17, background: write ? C.crimson : C.lineStrong, position: 'relative'}}>
          <span style={{position: 'absolute', top: 4, left: 4 + knob * 30, width: 26, height: 26, borderRadius: 13, background: '#fff'}} />
        </span>
        Also let it change data
      </div>
      <div style={{marginTop: 18, display: 'flex', justifyContent: 'flex-end', alignItems: 'center', gap: 14}}>
        {allowed ? <Chip color={C.green} style={{marginRight: 'auto'}}>Connected · read and write</Chip> : null}
        <Button>Do not allow</Button>
        <Button primary lit={(t >= 85.8 && t < 87.4) || allowed}>Allow</Button>
      </div>
    </Card>
    <Cursor stops={[[83.4, 1640, 940], [84.3, 540, 416], [85.8, 1330, 658], [88.4, 1330, 658], [89.6, 556, 592], [90.6, 556, 592], [91.4, 1335, 690]]} clicks={[84.4, 89.7, 91.6]} />
  </Shot>;
}

export const Steps = () => <>
  <CopyAddress />
  <AddConnector />
  <Consent />
  <Illustration />
</>;
