import DashboardCustomize from '@mui/icons-material/DashboardCustomizeOutlined';
import Refresh from '@mui/icons-material/Refresh';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Skeleton from '@mui/material/Skeleton';
import Stack from '@mui/material/Stack';
import Tooltip from '@mui/material/Tooltip';
import { useMemo, useState } from 'react';
import { translateSummary } from '../i18n/definition.ts';
import { t } from '../i18n/texts.ts';
import { summaryPath, useApi } from '../api.ts';
import { ChartGrid } from '../charts/SpecChart.tsx';
import { KpiTiles } from '../charts/KpiTiles.tsx';
import { usePortal } from '../context.ts';
import { useSavedLayout } from '../engine/layouts.ts';
import type { Summary } from '../types.ts';
import { BoardActions } from '../boards/BoardActions.tsx';
import { arranged, ArrangeOverview, isArrangement, type Arrangement } from './ArrangeOverview.tsx';
import { listLink } from './listFilters.ts';
import { visibleSections } from '../shell/Shell.tsx';
import { SectionHeader } from './SectionHeader.tsx';

/**
 * The portal's dashboard: KPI tiles and charts, computed for the viewer's time zone and date. A tile opens the list it
 * counts, and everyone arranges the page for themselves.
 */
export function OverviewSection() {
  const { definition, org, session } = usePortal();
  const path = useMemo(() => summaryPath(org.slug), [org.slug]);
  const { data: summary, error, loading, reload } = useApi<Summary>(path);
  const data = useMemo(() => summary && translateSummary(summary, definition), [summary, definition]);
  const layout = useSavedLayout<Arrangement>('overview', { validate: isArrangement });
  const [arranging, setArranging] = useState(false);
  const sections = useMemo(() => visibleSections(definition, session, org), [definition, session, org]);
  const kpis = data ? arranged(data.kpis, layout.value) : [];
  const charts = data ? arranged(data.charts, layout.value) : [];
  const linkTo = (id: string) => {
    const kpi = definition.kpis.find((k) => k.id === id);
    return kpi ? listLink(kpi, definition.modules, sections, org.slug) : null;
  };

  return (
    <Stack spacing={1.5}>
      <SectionHeader
        title={definition.name} description={definition.description}
        actions={(
          <>
            <Tooltip title={t('Refresh')}><IconButton aria-label={t('Refresh overview')} onClick={reload} disabled={loading}><Refresh fontSize="small" /></IconButton></Tooltip>
            {data && data.kpis.length + data.charts.length > 1 && <Tooltip title={t('Arrange')}><IconButton aria-label={t('Arrange the overview')} onClick={() => setArranging(true)}><DashboardCustomize fontSize="small" /></IconButton></Tooltip>}
            {definition.kpis.length + definition.widgets.length > 0 && <BoardActions id="overview" name={definition.name} />}
          </>
        )}
      />
      {error && <Alert severity="error" action={<Button color="inherit" onClick={reload}>{t('Retry')}</Button>}>{error.message}</Alert>}
      {!data && !error && <Skeleton variant="rounded" height={320} />}
      {kpis.length > 0 && <KpiTiles kpis={kpis} linkTo={linkTo} />}
      {data && <ChartGrid charts={charts} />}
      {data && arranging && (
        <ArrangeOverview layout={layout} onClose={() => setArranging(false)} kpis={data.kpis} charts={data.charts.map(({ id, title }) => ({ id, label: title }))} />
      )}
    </Stack>
  );
}
