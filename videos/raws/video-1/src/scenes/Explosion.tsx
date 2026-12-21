// 00–10s: rapid cuts of AI building things, then the question.
import {AbsoluteFill, random, useVideoConfig} from 'remotion';
import {C, Card, Center, Chip, enter, Globe, MONO, pop, ramp, SANS, Shot, useReel, useT, Window, Words} from '../kit';

const CODE = [
  ['agent', '> Build a booking app with payments'],
  ['', 'export async function createBooking(input) {'],
  ['', '  const slot = await db.slots.reserve(input.slotId);'],
  ['', '  const payment = await payments.charge(input.card);'],
  ['', '  await notify.customer(input.userId, slot);'],
  ['', '  return {slot, payment, status: "confirmed"};'],
  ['', '}'],
  ['done', '✓ 14 files generated'],
  ['done', '✓ API, UI and database ready'],
];

function CodeShot({at}: {at: number}) {
  const t = useT();
  const reel = useReel();
  const chars = Math.floor(Math.max(0, t - at) * 260);
  let used = 0;
  return <Window title="coding-agent — booking-app" style={{width: reel ? 1010 : 1080, height: reel ? 780 : 600}} glow={C.violet}>
    <div style={{padding: '26px 36px', fontFamily: MONO, fontSize: reel ? 28 : 25, lineHeight: reel ? 2.3 : 1.85}}>
      {CODE.map(([kind, line], i) => {
        const visible = line.slice(0, Math.max(0, chars - used));
        used += line.length;
        return <div key={i} style={{whiteSpace: 'pre', color: kind === 'agent' ? C.pink : kind === 'done' ? C.green : '#d5d0e0'}}>{visible || ' '}</div>;
      })}
    </div>
  </Window>;
}

function Phone({x, y, hue, title, delay, rotate}: {x: number; y: number; hue: string; title: string; delay: number; rotate: number}) {
  const t = useT();
  const p = pop(t, delay);
  return <Card style={{position: 'absolute', left: x, top: y + (1 - p) * 260, width: 300, height: 610, borderRadius: 44, opacity: Math.min(1, p),
    transform: `rotate(${rotate}deg)`, border: `3px solid ${C.lineStrong}`}}>
    <div style={{height: 230, background: `linear-gradient(150deg, ${hue}, ${C.card})`, padding: 26}}>
      <div style={{width: 96, height: 24, borderRadius: 12, background: '#09080b', margin: '0 auto 40px'}} />
      <div style={{fontFamily: SANS, fontSize: 34, fontWeight: 800, letterSpacing: '-0.03em'}}>{title}</div>
    </div>
    <div style={{padding: 22, display: 'grid', gap: 16}}>
      {[0, 1, 2].map((i) => <div key={i} style={{display: 'flex', gap: 14, alignItems: 'center', background: C.raised, borderRadius: 18, padding: 14,
        ...enter(t, delay + 0.2 + i * 0.1, 24)}}>
        <span style={{width: 48, height: 48, borderRadius: 14, background: `${hue}88`}} />
        <span style={{display: 'grid', gap: 8}}>
          <span style={{width: 140, height: 11, borderRadius: 6, background: '#5a5564'}} />
          <span style={{width: 90, height: 9, borderRadius: 5, background: '#3b3743'}} />
        </span>
      </div>)}
      <div style={{height: 56, borderRadius: 18, background: hue}} />
    </div>
  </Card>;
}

function LaunchShot({at}: {at: number}) {
  const t = useT();
  const {width, height} = useVideoConfig();
  const p = ramp(t, at, at + 1.2);
  return <Center>
    <Card style={{width: 1000, padding: 48}} glow={C.pink}>
      <div style={{display: 'flex', alignItems: 'center', gap: 30}}>
        <div style={{width: 120, height: 120, borderRadius: 30, background: `linear-gradient(135deg, ${C.pink}, ${C.violet})`}} />
        <div style={{flex: 1}}>
          <div style={{fontSize: 46, fontWeight: 800, letterSpacing: '-0.03em'}}>Your idea, launched</div>
          <div style={{fontSize: 24, color: C.soft, marginTop: 6}}>Product of the day</div>
        </div>
        <div style={{border: `2px solid ${C.pink}`, borderRadius: 18, padding: '18px 34px', textAlign: 'center', fontWeight: 800, fontSize: 36}}>
          ▲<div>{Math.round(1284 * p)}</div>
        </div>
      </div>
      <svg width="900" height="220" style={{marginTop: 36}}>
        <path d="M0 210 C160 205 220 190 330 170 S520 150 620 90 S780 40 900 8" fill="none" stroke={C.green} strokeWidth="6"
          strokeLinecap="round" strokeDasharray="1100" strokeDashoffset={1100 * (1 - p)} />
      </svg>
    </Card>
    {Array.from({length: 46}, (_, i) => {
      const a = random(`a${i}`) * Math.PI * 2;
      const d = ramp(t, at + 0.1, at + 1.1) * (260 + random(`d${i}`) * 700);
      return <span key={i} style={{position: 'absolute', left: width / 2 + Math.cos(a) * d, top: height / 2 + Math.sin(a) * d * 0.6, width: 14, height: 8,
        background: [C.pink, C.violet, C.green, C.amber][i % 4], transform: `rotate(${a * 200 + t * 300}deg)`, opacity: 1 - ramp(t, at + 0.8, at + 1.3)}} />;
    })}
  </Center>;
}

function ChatShot({at}: {at: number}) {
  const t = useT();
  const reel = useReel();
  const answer = 'Done. Your AI assistant is live: it can book, answer questions and take payments.';
  return <Center>
    <Window title="ai-product — assistant" style={{width: reel ? 990 : 1040, height: reel ? 760 : 560}} glow={C.violet}>
      <div style={{padding: 40, display: 'grid', gap: 24, fontSize: reel ? 36 : 30}}>
        <div style={{justifySelf: 'end', background: C.crimson, borderRadius: '24px 24px 6px 24px', padding: '20px 28px', ...enter(t, at + 0.05)}}>
          Create an AI product for my salon
        </div>
        <div style={{justifySelf: 'start', maxWidth: 760, background: C.raised, borderRadius: '24px 24px 24px 6px', padding: '22px 28px', lineHeight: 1.45, ...enter(t, at + 0.3)}}>
          {answer.slice(0, Math.max(0, Math.floor((t - at - 0.35) * 90)))}<span style={{color: C.pink}}>▍</span>
        </div>
        <div style={{display: 'flex', gap: 14, ...enter(t, at + 0.8)}}>
          <Chip color={C.green}>Deployed</Chip><Chip color={C.violet}>AI model connected</Chip><Chip color={C.amber}>Payments on</Chip>
        </div>
      </div>
    </Window>
  </Center>;
}

const TILES = ['chat-ai', 'dashboard', 'booking-app', 'image-gen', 'coding-agent', 'crm', 'voice-bot', 'marketplace', 'fitness-app', 'analytics', 'copilot', 'store',
  'tutor-ai', 'invoices', 'delivery', 'health-app', 'search-ai', 'social', 'docs-ai', 'payments'];

function Wall({at}: {at: number}) {
  const t = useT();
  const cols = useReel() ? 3 : 5;
  const out = ramp(t, at, at + 2.4);
  const dim = ramp(t, 8.4, 9);
  return <AbsoluteFill style={{transform: `scale(${1.5 - 0.45 * out}) rotate(${-3 + 3 * out}deg)`, opacity: 0.85 - 0.62 * dim,
    filter: `saturate(${1 - 0.7 * dim}) blur(${3 * dim}px)`}}>
    {TILES.map((name, i) => {
      const x = (i % cols) * (cols === 3 ? 380 : 400) - 30;
      const y = Math.floor(i / cols) * 280 - 10;
      const hue = [C.pink, C.violet, C.green, C.amber][i % 4];
      const p = pop(t, at + random(name) * 0.5);
      return <Window key={name} title={name} style={{position: 'absolute', left: x, top: y, width: 370, height: 250, transform: `scale(${p})`}}>
        <div style={{padding: 18, display: 'grid', gap: 12}}>
          <span style={{height: 60, borderRadius: 12, background: `linear-gradient(120deg, ${hue}88, ${hue}22)`}} />
          {[240, 190, 280].map((w, k) => <span key={k} style={{width: w - random(`${name}${k}`) * 80, height: 12, borderRadius: 6, background: C.lineStrong}} />)}
          <Chip color={C.green} style={{justifySelf: 'start', fontSize: 15}}>● live</Chip>
        </div>
      </Window>;
    })}
  </AbsoluteFill>;
}

export function Explosion() {
  const t = useT();
  const reel = useReel();
  return <AbsoluteFill style={{fontFamily: SANS, color: C.text}}>
    <Shot from={0} to={2.2} zoom={0.14}>
      <Center><Globe size={760} opacity={0.9 * ramp(t, 0, 0.5)} /></Center>
      <Center style={{padding: '0 40px'}}><Words text="AI CHANGED EVERYTHING" at={0.35} size={reel ? 134 : 118} accent={['EVERYTHING']} /></Center>
    </Shot>
    <Shot from={2.2} to={3.45}><Center><CodeShot at={2.2} /></Center></Shot>
    <Shot from={3.45} to={4.6}>
      <Phone x={reel ? 40 : 440} y={reel ? 640 : 190} hue={C.violet} title="FitTrack" delay={3.45} rotate={-8} />
      <Phone x={reel ? 390 : 810} y={reel ? 540 : 130} hue={C.crimson} title="BookIt" delay={3.55} rotate={0} />
      <Phone x={reel ? 740 : 1180} y={reel ? 640 : 190} hue="#1f8a68" title="ShopNow" delay={3.65} rotate={8} />
    </Shot>
    <Shot from={4.6} to={5.9}><LaunchShot at={4.6} /></Shot>
    <Shot from={5.9} to={7.45}><ChatShot at={5.9} /></Shot>
    <Shot from={7.45} to={10} zoom={0.04}>
      <Wall at={7.45} />
      <Center style={{gap: reel ? 60 : 36, padding: reel ? '0 50px' : 0}}>
        <Words text="EVERYONE CAN BUILD." at={7.55} size={reel ? 130 : 124} style={{textShadow: '0 10px 50px #000'}} />
        <Words text="BUT CAN EVERYONE VALIDATE?" at={8.75} size={reel ? 88 : 92} accent={['VALIDATE']} style={{textShadow: '0 10px 50px #000'}} />
      </Center>
    </Shot>
  </AbsoluteFill>;
}
