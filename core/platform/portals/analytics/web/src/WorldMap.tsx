import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { useTheme } from '@mui/material/styles';
import { centreOf } from './countries.ts';

const WIDTH = 360;
const HEIGHT = 180;

type Place = { key: string; label: string; visitors: number };

/**
 * Countries as dots on a plain map of the world, bigger for more visitors. Each dot says its country and figure in its
 * title; the table beside it has every figure, so the map only shows the picture. Countries with no known place are
 * named under it.
 */
export function WorldMap({ places }: Readonly<{ places: Place[] }>) {
  const theme = useTheme();
  const placed = places.flatMap((p) => {
    const at = centreOf(p.key);
    return at && p.visitors > 0 ? [{ ...p, lat: at[0], lon: at[1] }] : [];
  });
  const lost = places.filter((p) => p.visitors > 0 && !centreOf(p.key));
  const most = Math.max(1, ...placed.map((p) => p.visitors));
  return (
    <Box sx={{ minWidth: 0 }}>
      <Box
        component="svg" viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label="Where visitors are, as dots on a map of the world. The table has every figure."
        sx={{ display: 'block', width: '100%', maxWidth: 720, border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: 'background.default' }}
      >
        {[-60, -30, 0, 30, 60].map((lat) => <line key={`a${lat}`} x1={0} x2={WIDTH} y1={HEIGHT / 2 - lat} y2={HEIGHT / 2 - lat} stroke={theme.palette.divider} strokeWidth={lat === 0 ? 0.6 : 0.3} />)}
        {[-120, -60, 0, 60, 120].map((lon) => <line key={`o${lon}`} y1={0} y2={HEIGHT} x1={WIDTH / 2 + lon} x2={WIDTH / 2 + lon} stroke={theme.palette.divider} strokeWidth={lon === 0 ? 0.6 : 0.3} />)}
        {placed.map((p) => (
          <circle key={p.key} cx={WIDTH / 2 + p.lon} cy={HEIGHT / 2 - p.lat} r={2 + 8 * Math.sqrt(p.visitors / most)} fill={theme.palette.primary.main} fillOpacity={0.55} stroke={theme.palette.primary.main} strokeWidth={0.5}>
            <title>{`${p.label}: ${p.visitors.toLocaleString()} visitors`}</title>
          </circle>
        ))}
      </Box>
      {lost.length > 0 && (
        <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 0.5 }}>
          {`Not on the map: ${lost.map((p) => `${p.label} (${p.visitors.toLocaleString()})`).join(', ')}.`}
        </Typography>
      )}
      <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 0.5 }}>
        Where a visitor is comes from the time zone of their device, so the map shows countries only: no address is kept, and no city is known.
      </Typography>
    </Box>
  );
}
