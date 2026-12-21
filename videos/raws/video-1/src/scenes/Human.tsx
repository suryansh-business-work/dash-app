// 52–63s: an engineer verifies findings, compares evidence and approves the report.
import {AbsoluteFill} from 'remotion';
import {C, Card, Chip, Cursor, enter, MONO, Illustrative, pop, ramp, SANS, useRamp, useReel, useT, Window, Words} from '../kit';

const FINDINGS: [string, string, string, number][] = [
  ['Access rule lets users read other bookings', 'High', C.red, 57.9],
  ['Assistant invents a refund policy', 'High', C.red, 58.5],
  ['Checkout fails on slow networks', 'Medium', C.amber, 59.1],
  ['Search has no database index', 'Medium', C.amber, 59.7],
];

const TRACE: [string, number, number, string][] = [
  ['POST /bookings', 0, 1, C.violet], ['auth.check', 0.02, 0.12, C.green], ['db.read bookings', 0.15, 0.3, C.red],
  ['model.answer', 0.46, 0.4, C.amber], ['notify.send', 0.87, 0.1, C.green],
];

const HEADLINES: [string, number, number, string][] = [
  ['AI-POWERED EXECUTION.', 52.3, 55, 'EXECUTION'],
  ['ENGINEER-LED VALIDATION.', 55, 59.7, 'ENGINEER-LED'],
  ['EVIDENCE-DRIVEN DECISIONS.', 59.7, 63, 'EVIDENCE-DRIVEN'],
];

export function Human() {
  const t = useT();
  const reel = useReel();
  const tilt = useRamp(52, 54.2);
  const approved = t >= 61.6;
  return <AbsoluteFill style={{fontFamily: SANS, color: C.text}}>
    {HEADLINES.map(([text, from, to, accent]) => t >= from && t < to ? <div key={text} style={{position: 'absolute', left: 0, right: 0, top: reel ? 205 : 108, padding: reel ? '0 50px' : 0, opacity: 1 - ramp(t, to - 0.2, to)}}>
      <Words text={text} at={from + 0.1} size={70} accent={[accent]} />
    </div> : null)}

    <div style={{position: 'absolute', left: reel ? 40 : 130, top: reel ? 370 : 222, width: reel ? 1000 : 1660, transform: `perspective(2200px) rotateX(${14 * (1 - tilt)}deg) scale(${0.9 + 0.1 * tilt})`, ...{opacity: tilt}}}>
      <Window title="validation-report — engineer review" style={{height: reel ? 1070 : 700}} glow={approved ? C.green : C.lineStrong}>
        <div style={{display: 'grid', gridTemplateColumns: reel ? '1fr' : '640px 1fr', alignContent: 'start', height: reel ? 1020 : 650}}>
          <div style={{borderRight: reel ? 'none' : `1px solid ${C.line}`, borderBottom: reel ? `1px solid ${C.line}` : 'none', padding: reel ? '18px 24px' : 24, display: 'grid', gap: reel ? 10 : 14, alignContent: 'start'}}>
            <div style={{fontSize: 21, color: C.muted, fontWeight: 600}}>AGENT FINDINGS</div>
            {FINDINGS.map(([title, level, color, verifiedAt], i) => {
              const verified = t >= verifiedAt;
              return <div key={title} style={{border: `1.5px solid ${verified ? C.green : C.line}`, background: verified ? `${C.green}12` : C.card, borderRadius: 14, padding: reel ? '12px 20px' : '16px 20px', ...enter(t, 52.6 + i * 0.22)}}>
                <div style={{fontSize: 23, fontWeight: 600}}>{title}</div>
                <div style={{display: 'flex', gap: 10, marginTop: 10}}>
                  <Chip color={color} style={{fontSize: 15}}>{level}</Chip>
                  <Chip color={verified ? C.green : C.soft} style={{fontSize: 15, transform: `scale(${verified ? 0.85 + 0.15 * pop(t, verifiedAt) : 1})`}}>{verified ? '✓ Verified by engineer' : 'Awaiting review'}</Chip>
                </div>
              </div>;
            })}
          </div>
          <div style={{padding: reel ? '18px 24px' : 28}}>
            <div style={{fontSize: 21, color: C.muted, fontWeight: 600, marginBottom: reel ? 10 : 16}}>TRACE</div>
            {TRACE.map(([name, from, width, color], i) => <div key={name} style={{display: 'grid', gridTemplateColumns: '230px 1fr', alignItems: 'center', marginBottom: reel ? 6 : 12, ...enter(t, 53.4 + i * 0.2, 10)}}>
              <span style={{fontFamily: MONO, fontSize: 18, color: C.soft}}>{name}</span>
              <span style={{position: 'relative', height: 24}}>
                <span style={{position: 'absolute', left: `${from * 100}%`, width: `${width * 100 * ramp(t, 53.6 + i * 0.25, 54.5 + i * 0.25)}%`, height: 24, borderRadius: 6, background: color}} />
              </span>
            </div>)}
            <div style={{display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 18, marginTop: reel ? 14 : 30}}>
              {[['EXPECTED', C.green, '403 Forbidden', 'Another user’s booking is never returned.'], ['OBSERVED', C.red, '200 OK', 'Booking returned to the wrong account.']].map(([label, color, code, note], i) =>
                <Card key={label} glow={t > 55.8 ? color : undefined} style={{padding: reel ? 18 : 22, ...enter(t, 55.4 + i * 0.3)}}>
                  <div style={{fontSize: 18, color: C.muted, fontWeight: 600}}>{label}</div>
                  <div style={{fontFamily: MONO, fontSize: 36, color, marginTop: 8}}>{code}</div>
                  <div style={{fontSize: 19, color: C.soft, marginTop: 8, lineHeight: 1.4}}>{note}</div>
                </Card>)}
            </div>
            <div style={{display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 16, marginTop: reel ? 18 : 34}}>
              <span style={{fontSize: 21, color: C.soft, ...enter(t, 60.3)}}>Recommendation: enforce ownership on every read. <b style={{color: C.green}}>Evidence attached.</b></span>
              <span style={{background: approved ? C.green : C.pink, color: '#160409', fontWeight: 800, fontSize: 24, padding: '18px 34px', borderRadius: 14,
                transform: `scale(${approved ? 0.92 + 0.08 * pop(t, 61.6) : 1})`, whiteSpace: 'nowrap', ...{opacity: ramp(t, 55.5, 56)}}}>{approved ? '✓ Report approved' : 'Approve report'}</span>
            </div>
          </div>
        </div>
      </Window>
    </div>
    <Cursor stops={reel
      ? [[56.4, 960, 700], [57.8, 420, 525], [58.4, 440, 637], [59, 420, 749], [59.65, 420, 861], [60.4, 600, 1180], [61.5, 910, 1385], [63, 930, 1395]]
      : [[56.4, 1500, 420], [57.8, 420, 420], [58.4, 440, 535], [59, 420, 650], [59.65, 420, 765], [60.4, 900, 760], [61.5, 1650, 838], [63, 1680, 850]]}
      clicks={[57.9, 58.5, 59.1, 59.7, 61.6]} />
    <Illustrative />
  </AbsoluteFill>;
}
