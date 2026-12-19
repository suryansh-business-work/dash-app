import Box from '@mui/material/Box';
import Card from '@mui/material/Card';
import CardActionArea from '@mui/material/CardActionArea';
import CardContent from '@mui/material/CardContent';
import Typography from '@mui/material/Typography';
import { Link } from 'react-router-dom';
import { formatValue } from '../format.ts';
import type { KpiValue } from '../types.ts';

/** Headline numbers as stat tiles: label, compact value and what it counts. `linkTo`: the page behind a number, if it has one. */
export function KpiTiles({ kpis, linkTo }: Readonly<{ kpis: KpiValue[]; linkTo?: (id: string) => string | null }>) {
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(200px, 100%), 1fr))', gap: 2 }}>
      {kpis.map((kpi) => {
        const link = linkTo?.(kpi.id);
        const tile = (
          <CardContent>
            <Typography variant="body2" color="text.secondary" noWrap title={kpi.label}>{kpi.label}</Typography>
            <Typography component="p" sx={{ fontSize: '1.625rem', lineHeight: 1.3, fontWeight: 700, letterSpacing: '-0.01em', fontVariantNumeric: 'tabular-nums', my: 0.5 }} title={formatValue(kpi.value, kpi.format, kpi.currency)}>
              {formatValue(kpi.value, kpi.format, kpi.currency, true)}
            </Typography>
            <Typography variant="caption" component="p">{kpi.hint}</Typography>
          </CardContent>
        );
        return <Card key={kpi.id}>{link ? <CardActionArea component={Link} to={link} sx={{ height: '100%' }}>{tile}</CardActionArea> : tile}</Card>;
      })}
    </Box>
  );
}
