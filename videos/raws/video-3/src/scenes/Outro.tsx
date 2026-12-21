// What to do next.
import {C, Center, enter, LogoMark, MONO, pop, SANS, Shot, useT, Wordmark, Words} from '../../../video-1/src/kit';
import {CTA, DURATION, L, w} from '../time';

export function Outro() {
  const t = useT();
  const seven = w(16, 'seven');
  return <Shot from={CTA} to={DURATION + 1} zoom={0.03}>
    <Center style={{flexDirection: 'column', gap: 38, paddingBottom: 90}}>
      <div style={{display: 'flex', alignItems: 'center', gap: 28}}>
        <LogoMark width={200} at={CTA + 0.1} />
        <Wordmark size={96} />
      </div>
      <Words text="Have an idea?" at={L[16]} size={92} step={0.14} accent={['idea']} />
      <div style={{display: 'flex', alignItems: 'center', gap: 18, fontFamily: SANS, ...enter(t, seven - 0.6)}}>
        {Array.from({length: 7}, (_, i) => {
          const lit = t >= seven + i * 0.11;
          return <span key={i} style={{width: 62, height: 62, borderRadius: 31, display: 'grid', placeItems: 'center', fontSize: 28, fontWeight: 800,
            color: C.text, background: lit ? C.crimson : 'transparent', border: `2px solid ${lit ? C.pink : C.lineStrong}`,
            transform: `scale(${lit ? 0.8 + 0.2 * pop(t, seven + i * 0.11) : 0.9})`}}>{i + 1}</span>;
        })}
        <span style={{fontSize: 30, color: C.soft, marginLeft: 14}}>Write it down in seven steps</span>
      </div>
      <div style={{fontFamily: MONO, fontSize: 40, color: C.text, padding: '22px 50px', borderRadius: 999, border: `2px solid ${C.pink}`, ...enter(t, w(16, 'dashapp') - 0.3)}}>
        dashapp.cloud/build-your-mvp
      </div>
      <Words text="Agents build. People decide." at={w(17, 'Agents') - 0.1} size={60} step={0.3} accent={['People', 'decide']} />
    </Center>
    <div style={{position: 'absolute', left: 0, right: 0, top: 880, textAlign: 'center', fontFamily: SANS, fontSize: 20, color: C.muted}}>
      The 30 days start once your PRD is signed off. App Store and Google Play review time is extra.
    </div>
  </Shot>;
}
