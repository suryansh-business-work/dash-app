/** Risks and audits on one page: what is late, where the risks stand before and after the controls, the audits of the last year and the last management review. */
import { Card, formatDate, Line, Lines, Loaded, Page, sectionPath, Side, StatusChip, tokens, useApi, usePortal } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { Link as RouterLink } from 'react-router-dom';
import { api, type Band, type HeatCell, type LateList, type RiskOverviewData } from './api.ts';

const STEPS = [1, 2, 3, 4, 5];
const BANDS: Record<Band, { label: string; colour: string }> = {
  low: { label: 'Low', colour: 'color-mix(in srgb, var(--dash-success) 16%, var(--dash-card))' },
  medium: { label: 'Medium', colour: 'color-mix(in srgb, var(--dash-warning) 20%, var(--dash-card))' },
  high: { label: 'High', colour: 'color-mix(in srgb, var(--dash-error) 16%, var(--dash-card))' },
  critical: { label: 'Critical', colour: 'color-mix(in srgb, var(--dash-error) 34%, var(--dash-card))' },
};
const cellSx = { textAlign: 'center', borderRadius: 1, py: { xs: 1, sm: 1.25 }, minWidth: 0 } as const;

/** Likelihood by impact: how many open risks stand on each square, in the colour of its band. */
export function HeatMap({ title, cells }: Readonly<{ title: string; cells: HeatCell[] }>) {
  const at = (likelihood: number, impact: number) => cells.find((c) => c.likelihood === likelihood && c.impact === impact);
  return (
    <Card title={title}>
      <Box role="table" aria-label={title} sx={{ display: 'grid', gap: 0.5 }}>
        {[...STEPS].reverse().map((likelihood) => (
          <Box key={likelihood} role="row" sx={{ display: 'grid', gap: 0.5, gridTemplateColumns: '1.5rem repeat(5, minmax(0, 1fr))', alignItems: 'center' }}>
            <Typography role="rowheader" variant="caption" color="text.secondary" aria-label={`Likelihood ${likelihood}`}>{likelihood}</Typography>
            {STEPS.map((impact) => {
              const cell = at(likelihood, impact);
              const band = BANDS[cell?.band ?? 'low'];
              const count = cell?.count ?? 0;
              return (
                <Box key={impact} role="cell" aria-label={`Likelihood ${likelihood}, impact ${impact}, ${band.label.toLowerCase()}: ${count}`} sx={{ ...cellSx, bgcolor: band.colour, color: tokens.text, fontWeight: 650 }}>
                  {count || '\u00a0'}
                </Box>
              );
            })}
          </Box>
        ))}
        <Box aria-hidden sx={{ display: 'grid', gap: 0.5, gridTemplateColumns: '1.5rem repeat(5, minmax(0, 1fr))' }}>
          <span />
          {STEPS.map((impact) => <Typography key={impact} variant="caption" color="text.secondary" sx={{ textAlign: 'center' }}>{impact}</Typography>)}
        </Box>
      </Box>
      <Stack direction="row" sx={{ gap: 1.5, mt: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <Typography variant="caption" color="text.secondary">Up: likelihood. Across: impact.</Typography>
        {Object.values(BANDS).map((b) => (
          <Stack key={b.label} direction="row" sx={{ gap: 0.5, alignItems: 'center' }}>
            <Box aria-hidden sx={{ width: 12, height: 12, borderRadius: 0.5, bgcolor: b.colour, border: `1px solid ${tokens.border}` }} />
            <Typography variant="caption">{b.label}</Typography>
          </Stack>
        ))}
      </Stack>
    </Card>
  );
}

function LateCard({ title, empty, section, late }: Readonly<{ title: string; empty: string; section: string; late: LateList }>) {
  const { org } = usePortal();
  const all = <Link component={RouterLink} to={sectionPath(org.slug, section)} variant="body2" aria-label={`Open the list: ${title}`}>Open</Link>;
  const more = late.count - late.items.length;
  return (
    <Lines title={title} empty={empty} action={<Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>{late.count > 0 && <StatusChip label={String(late.count)} tone="bad" />}{all}</Stack>}>
      {[
        ...late.items.map((r) => <Line key={r.id} main={r.title} detail={[r.number, `due ${formatDate(r.due)}`, r.owner || 'no owner'].filter(Boolean).join(' · ')} />),
        ...(more > 0 ? [<Line key="more" main={`and ${more} more`} />] : []),
      ]}
    </Lines>
  );
}

function Overview({ data }: Readonly<{ data: RiskOverviewData }>) {
  const { org } = usePortal();
  const last = data.lastReview;
  return (
    <>
      <Side columns={3}>
        <LateCard title="Late findings" empty="No corrective action is late." section="findings" late={data.findings} />
        <LateCard title="Risks to look at again" empty="Every risk was reviewed in time." section="risks" late={data.risks} />
        <LateCard title="Late review actions" empty="Nothing from a management review is late." section="review-actions" late={data.actions} />
      </Side>
      <Side>
        <HeatMap title="Open risks before controls" cells={data.before} />
        <HeatMap title="Open risks now" cells={data.after} />
      </Side>
      <Side>
        <Lines title="Audits by standard" empty="The list of standards is empty.">
          {data.audits.map((a) => (
            <Line
              key={a.standard}
              main={a.label}
              detail={`${a.done} done in the last year, ${a.planned} planned`}
              end={a.done === 0 && a.standard ? <StatusChip label="None this year" tone="warn" /> : undefined}
            />
          ))}
        </Lines>
        <Card title="Last management review" action={<Link component={RouterLink} to={sectionPath(org.slug, 'management-reviews')} variant="body2">All reviews</Link>}>
          {last
            ? (
              <Stack spacing={1}>
                <Typography variant="body2" sx={{ fontWeight: 600 }}>{last.title}</Typography>
                <Typography variant="body2" color="text.secondary">
                  Held on {formatDate(last.heldOn)}{last.nextOn && `, the next one on ${formatDate(last.nextOn)}`}
                </Typography>
                {last.decisions && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{last.decisions}</Typography>}
              </Stack>
            )
            : <Typography variant="body2" color="text.secondary">No management review is written down yet.</Typography>}
        </Card>
      </Side>
    </>
  );
}

export function RiskOverview({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const loaded = useApi<RiskOverviewData>(api.riskOverview(org.slug));
  return (
    <Page title={title} description="What is late in your risks, findings and management reviews, and where the risks stand.">
      <Loaded state={loaded}>{(data) => <Overview data={data} />}</Loaded>
    </Page>
  );
}
