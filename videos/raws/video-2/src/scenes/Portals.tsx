// One screen per group: a card for every portal, lit as the narrator reaches it, each with its MCP address.
import {C, Card, enter, MONO, pop, SANS, Shot, useT} from '../../../video-1/src/kit';
import {GROUPS, type Group} from '../portals';

const WIDTH: Record<number, number> = {4: 438, 3: 540, 2: 740};

function Screen({group}: {group: Group}) {
  const t = useT();
  const latest = [...group.portals].reverse().find((portal) => t >= portal.at);
  const tall = group.portals.length <= 3;
  return <Shot from={group.from} to={group.to} zoom={0.02}>
    <div style={{position: 'absolute', top: 92, left: 0, right: 0, textAlign: 'center', fontFamily: SANS, ...enter(t, group.from + 0.05)}}>
      <div style={{fontSize: 62, fontWeight: 800, letterSpacing: '-0.04em', color: C.text}}>
        <span style={{color: group.color}}>{group.name}</span> · {group.portals.length} portals
      </div>
      <div style={{fontSize: 28, color: C.soft, marginTop: 4}}>{group.tagline}</div>
    </div>
    <div style={{position: 'absolute', left: 40, right: 40, top: 250, bottom: 170, display: 'flex', flexWrap: 'wrap',
      justifyContent: 'center', alignContent: 'center', gap: 24}}>
      {group.portals.map((portal, i) => {
        const shown = pop(t, group.from + 0.15 + i * 0.07);
        const spoken = t >= portal.at;
        const current = latest?.id === portal.id;
        return <Card key={portal.id} glow={current ? group.color : undefined} style={{width: WIDTH[group.columns],
          padding: tall ? '40px 40px' : '24px 26px', opacity: shown * (spoken ? 1 : 0.34), transform: `scale(${0.9 + 0.1 * shown + (current ? 0.025 : 0)})`}}>
          <div style={{fontSize: 37, fontWeight: 800, letterSpacing: '-0.02em'}}>{portal.name}</div>
          <div style={{marginTop: tall ? 22 : 12, display: 'flex', flexDirection: 'column', gap: tall ? 16 : 7}}>
            {portal.does.map((line) => <div key={line} style={{display: 'flex', gap: 12, alignItems: 'center', fontSize: tall ? 27 : 23, color: C.soft}}>
              <span style={{width: 8, height: 8, borderRadius: 4, background: group.color, flex: 'none'}} />{line}
            </div>)}
          </div>
          <div style={{marginTop: tall ? 28 : 16, fontFamily: MONO, fontSize: 18, color: spoken ? group.color : C.muted}}>{portal.id}.dashapp.cloud/mcp</div>
        </Card>;
      })}
    </div>
  </Shot>;
}

export const Portals = () => <>{GROUPS.map((group) => <Screen key={group.name} group={group} />)}</>;
