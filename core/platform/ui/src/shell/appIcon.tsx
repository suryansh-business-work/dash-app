import { useId, type ReactNode } from 'react';
import data from './appIcons.json';

/**
 * One part of an icon on its 24-unit grid: `a` the deep layer (brand gradient), `b` the light layer laid over or under it,
 * `as` / `bs` the same as strokes, `k` / `ks` a cut-out (shape / stroke) that makes everything drawn before it transparent.
 */
export type IconPart = readonly [kind: string, d: string, width?: number];

const ICONS = data.icons as unknown as Readonly<Record<string, readonly IconPart[]>>;

/** The portal's icon parts, by its id; a portal without its own icon gets the generic one. */
export function iconParts(id: string): readonly IconPart[] {
  return ICONS[id] ?? ICONS.generic!;
}

const isCut = (kind: string) => kind === 'k' || kind === 'ks';

function paint([kind, d, width]: IconPart, key: string, colour: string): ReactNode {
  if (kind.endsWith('s')) {
    return <path key={key} d={d} fill="none" stroke={colour} strokeWidth={width} strokeLinecap="round" strokeLinejoin="round" />;
  }
  return <path key={key} d={d} fill={colour} fillOpacity={kind === 'b' ? 0.88 : undefined} />;
}

function gradient(id: string, stops: readonly string[]): ReactNode {
  return (
    <linearGradient key={id} id={id} gradientUnits="userSpaceOnUse" x1="3" y1="2" x2="21" y2="22">
      {stops.map((colour, i) => <stop key={colour} offset={i / (stops.length - 1)} stopColor={colour} />)}
    </linearGradient>
  );
}

/**
 * A portal's dual-tone icon: soft brand gradients in two overlapping layers, no tile. Cut-outs are masks, so the
 * icon sits on any surface (light, dark, a selected launcher item); `size` is its side in pixels.
 */
export function AppIcon({ id, size = 40 }: Readonly<{ id: string; size?: number }>) {
  const uid = useId().replace(/[^\w-]/g, '');
  const a = `${uid}a`, b = `${uid}b`;
  const masks: ReactNode[] = [];
  let body: ReactNode[] = [];
  let cuts: IconPart[] = [];
  const cutOut = () => {
    if (cuts.length === 0) return;
    const mask = `${uid}m${masks.length}`;
    masks.push(
      <mask key={mask} id={mask} maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24">
        <rect width="24" height="24" fill="#fff" />
        {cuts.map((part, i) => paint(part, `c${i}`, '#000'))}
      </mask>,
    );
    body = [<g key={mask} mask={`url(#${mask})`}>{body}</g>];
    cuts = [];
  };
  iconParts(id).forEach((part, i) => {
    if (isCut(part[0])) {
      cuts.push(part);
      return;
    }
    cutOut();
    body.push(paint(part, `p${i}`, `url(#${part[0].startsWith('a') ? a : b})`));
  });
  cutOut();
  return (
    <svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" width={size} height={size} style={{ display: 'block', flexShrink: 0 }}>
      <defs>
        {gradient(a, data.gradients.a)}
        {gradient(b, data.gradients.b)}
        {masks}
      </defs>
      {body}
    </svg>
  );
}
