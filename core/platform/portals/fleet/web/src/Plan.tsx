/** A plain map without streets: where riders and stops are to each other. Each point opens Google Maps. */
import Box from '@mui/material/Box';
import { useTheme } from '@mui/material/styles';

export type Point = { id: string; label: string; kind: 'rider' | 'pickup' | 'drop'; lat: number; lng: number };

const W = 800;
const H = 480;
const EDGE = 60;

/** Places the points on the sheet: north is up, and a kilometre is as long in both directions. */
export function sheet(points: readonly Point[]): Array<Point & { x: number; y: number }> {
  if (points.length === 0) return [];
  const lats = points.map((p) => p.lat);
  const lngs = points.map((p) => p.lng);
  const mid = { lat: (Math.min(...lats) + Math.max(...lats)) / 2, lng: (Math.min(...lngs) + Math.max(...lngs)) / 2 };
  const narrow = Math.cos((mid.lat * Math.PI) / 180);
  // At least about a kilometre, so that one place does not fill the sheet.
  const wide = Math.max((Math.max(...lngs) - Math.min(...lngs)) * narrow, 0.01);
  const high = Math.max(Math.max(...lats) - Math.min(...lats), 0.01);
  const scale = Math.min((W - 2 * EDGE) / wide, (H - 2 * EDGE) / high);
  return points.map((p) => ({ ...p, x: W / 2 + (p.lng - mid.lng) * narrow * scale, y: H / 2 - (p.lat - mid.lat) * scale }));
}

export function Plan({ label, points }: Readonly<{ label: string; points: readonly Point[] }>) {
  const { palette } = useTheme();
  const colors = { rider: palette.primary.main, pickup: palette.warning.main, drop: palette.success.main };
  return (
    <Box component="svg" viewBox={`0 0 ${W} ${H}`} role="group" aria-label={label} sx={{ width: '100%', display: 'block', bgcolor: 'action.hover', borderRadius: 1 }}>
      {sheet(points).map((p) => (
        <a key={p.id} href={`https://www.google.com/maps/search/?api=1&query=${p.lat},${p.lng}`} target="_blank" rel="noreferrer" aria-label={p.label}>
          {p.kind === 'rider' ? <circle cx={p.x} cy={p.y} r={11} fill={colors.rider} /> : <rect x={p.x - 9} y={p.y - 9} width={18} height={18} rx={3} fill={colors[p.kind]} />}
          <text x={p.x} y={p.y + 28} textAnchor="middle" fontSize={15} fill={palette.text.primary}>{p.label}</text>
        </a>
      ))}
    </Box>
  );
}
