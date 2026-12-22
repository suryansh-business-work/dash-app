/** The cities members gave as dots on a plain map of the world, bigger for more people. */
import { Card } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { useTheme } from '@mui/material/styles';
import type { MapCity } from './api.ts';

const WIDTH = 360;
const HEIGHT = 180;

/**
 * Each dot says its city and count in its title; the bars beside it hold every figure, so the map only shows the picture.
 * A city that matches no place with a latitude and a longitude (Locations) is named under it.
 */
export function CityMap({ cities }: Readonly<{ cities: MapCity[] }>) {
  const theme = useTheme();
  const placed = cities.flatMap((c) => (c.lat === null || c.lon === null ? [] : [{ ...c, lat: c.lat, lon: c.lon }]));
  const lost = cities.filter((c) => c.lat === null || c.lon === null);
  const most = Math.max(1, ...placed.map((c) => c.count));
  return (
    <Box sx={{ flex: 1, width: '100%', minWidth: 0 }}>
      <Card title="Where they are">
        <Box
          component="svg" viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label="Where members are, as dots on a map of the world. The cities list has every figure."
          sx={{ display: 'block', width: '100%', border: 1, borderColor: 'divider', borderRadius: 1, bgcolor: 'background.default' }}
        >
          {[-60, -30, 0, 30, 60].map((lat) => <line key={`a${lat}`} x1={0} x2={WIDTH} y1={HEIGHT / 2 - lat} y2={HEIGHT / 2 - lat} stroke={theme.palette.divider} strokeWidth={lat === 0 ? 0.6 : 0.3} />)}
          {[-120, -60, 0, 60, 120].map((lon) => <line key={`o${lon}`} y1={0} y2={HEIGHT} x1={WIDTH / 2 + lon} x2={WIDTH / 2 + lon} stroke={theme.palette.divider} strokeWidth={lon === 0 ? 0.6 : 0.3} />)}
          {placed.map((c) => (
            <circle key={c.label} cx={WIDTH / 2 + c.lon} cy={HEIGHT / 2 - c.lat} r={2 + 8 * Math.sqrt(c.count / most)} fill={theme.palette.primary.main} fillOpacity={0.55} stroke={theme.palette.primary.main} strokeWidth={0.4}>
              <title>{`${c.label}: ${c.count} ${c.count === 1 ? 'member' : 'members'}`}</title>
            </circle>
          ))}
        </Box>
        {placed.length === 0 && <Typography variant="body2" color="text.secondary" sx={{ mt: 1 }}>No city matches a place with a latitude and a longitude yet. Add them to the place in Locations.</Typography>}
        {lost.length > 0 && placed.length > 0 && (
          <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 0.5 }}>
            {`Not on the map: ${lost.map((c) => `${c.label} (${c.count})`).join(', ')}.`}
          </Typography>
        )}
      </Card>
    </Box>
  );
}
