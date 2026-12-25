/** One competitor: its scores next to yours, its figures over time, the pages of its website, what AI says and what to do. */
import {
  canManage, Card, DetailHero, formatDateTime, formatValue, ScoreRing, StatTile, StatusChip, TrendChart, UrlTabs, useApi, useConfirm, usePortal,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Empty, Loading, networkName, Problem, Status, useRun } from '../common.tsx';
import {
  analyseCompetitor, checkWebsite, competitorPath, PART_NAMES, PARTS, refreshCompetitor, removeCompetitor, type Analysis, type Detail, type Figure, type Scores,
} from './api.ts';
import { CompetitorDialog, FiguresDialog } from './dialogs.tsx';
import { SuggestionCards } from './Suggestions.tsx';

/** One line per network with the last known value carried on, for a chart. */
export function series(figures: Figure[], key: 'followers' | 'rating') {
  const known = figures.filter((f) => f[key] !== null);
  const labels = [...new Set(known.map((f) => f.day))].sort();
  return {
    labels,
    series: [...new Set(known.map((f) => f.network))].map((network) => {
      const mine = known.filter((f) => f.network === network);
      const at = (day: string) => mine.findLast((f) => f.day <= day) ?? mine[0]!;
      return { key: network, label: network === 'google' ? 'Google ratings' : networkName(network), data: labels.map((day) => at(day)[key]!) };
    }),
  };
}

const Away = ({ href, children }: Readonly<{ href: string; children: string }>) => <Link href={href} target="_blank" rel="noopener noreferrer">{children}</Link>;

export function CompetitorPage({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const page = useApi<Detail>(competitorPath(org.slug, id));
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const [dialog, setDialog] = useState<'edit' | 'figures' | null>(null);
  const [steps, setSteps] = useState<Detail['steps']>([]);
  const done = () => {
    setDialog(null);
    page.reload();
  };
  const d = page.data;
  const back = <Box><Button color="inherit" onClick={onBack}>Back to all competitors</Button></Box>;
  if (!d) return <Stack spacing={1.5}>{back}{page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />}</Stack>;
  const c = d.competitor;

  const refresh = async () => {
    await run(async () => setSteps((await refreshCompetitor(org.slug, id)).steps));
    page.reload();
  };
  const analyse = async () => {
    if (await run(() => analyseCompetitor(org.slug, id), 'The analysis is ready.')) page.reload();
  };
  const check = async () => {
    if (await run(() => checkWebsite(org.slug, id), 'The website was checked.')) page.reload();
  };
  const remove = async () => {
    if (!(await confirm({ title: `Delete ${c.name}?`, message: 'Its figures, pages, analyses and suggestions go too. Archive it to keep them.', confirmLabel: 'Delete', destructive: true }))) return;
    if (await run(() => removeCompetitor(org.slug, id), 'Competitor deleted.')) onBack();
  };

  return (
    <Stack spacing={1.5}>
      {back}
      <DetailHero
        title={c.name}
        subtitle={[c.category, c.place].filter(Boolean).join(' · ')}
        chips={<><Status value={c.status} />{c.own && <StatusChip label="Your own business" tone="info" />}</>}
        aside={<ScoreRing score={c.score} size={64} label="Overall score" />}
        actions={(
          <>
            <Button variant="contained" onClick={() => setDialog('figures')}>Write down figures</Button>
            {manager && (
              <>
                <Button color="inherit" variant="outlined" disabled={busy || c.status === 'archived'} onClick={() => void refresh()}>Refresh now</Button>
                {!c.own && <Button color="inherit" variant="outlined" disabled={busy} onClick={() => void analyse()}>Analyse with AI</Button>}
                <Button color="inherit" variant="outlined" onClick={() => setDialog('edit')}>Edit</Button>
                <Button color="error" variant="outlined" disabled={busy} onClick={() => void remove()}>Delete</Button>
              </>
            )}
          </>
        )}
        stats={(
          <>
            <StatTile label="Rank" value={c.rank ?? '—'} />
            <StatTile label="Followers" value={formatValue(c.facts.followers, 'number')} hint={c.facts.growth !== null && `${c.facts.growth}% in 30 days`} />
            <StatTile label="Engagement" value={c.facts.engagement === null ? '—' : `${c.facts.engagement}%`} />
            <StatTile label="Posts a week" value={formatValue(c.facts.postsPerWeek, 'number')} />
            <StatTile label="Rating" value={c.facts.rating ?? '—'} hint={c.facts.reviews !== null && `${formatValue(c.facts.reviews, 'number')} ratings`} />
            <StatTile label="Refreshed" value={c.refreshedAt ? formatDateTime(c.refreshedAt) : 'Never'} />
          </>
        )}
      />
      {steps!.map((s) => <Alert key={s.label} severity={s.ok ? 'success' : 'warning'}>{s.label}: {s.detail}</Alert>)}
      {c.problem && steps!.length === 0 && <Alert severity="warning">The last refresh had a problem. {c.problem}</Alert>}
      <UrlTabs
        label="Competitor details"
        items={[
          { value: 'scores', label: 'Scores', content: <ScoresTab detail={d} /> },
          { value: 'figures', label: 'Figures', content: <FiguresTab figures={d.figures} /> },
          { value: 'pages', label: 'Pages', count: d.pages.length, content: <PagesTab detail={d} /> },
          { value: 'website', label: 'Website', content: <WebsiteTab detail={d} busy={busy} onCheck={manager && c.website ? () => void check() : undefined} /> },
          { value: 'analysis', label: 'AI analysis', count: d.analyses.length, content: <AnalysisTab analyses={d.analyses} /> },
          { value: 'suggestions', label: 'Suggestions', count: d.suggestions.length, content: <SuggestionCards items={d.suggestions} onChanged={page.reload} /> },
        ]}
      />
      {dialog === 'edit' && <CompetitorDialog competitor={c} own={c.own} onClose={() => setDialog(null)} onDone={done} />}
      {dialog === 'figures' && <FiguresDialog competitor={c} onClose={() => setDialog(null)} onDone={done} />}
    </Stack>
  );
}

function ScoresTab({ detail: { competitor: c, own, average } }: Readonly<{ detail: Detail }>) {
  const rows: Array<[string, Scores]> = [[c.name, c.parts]];
  if (own && !c.own) rows.push(['You', own]);
  rows.push(['Average competitor', average]);
  return (
    <Card>
      <TrendChart
        title="Scores next to each other"
        description="From 0 to 100. A part without a figure shows as 0 here and does not count in the score."
        type="bar"
        axis="category"
        labels={PARTS.map((p) => PART_NAMES[p])}
        series={rows.map(([label, parts]) => ({ key: label, label, data: PARTS.map((p) => parts[p] ?? 0) }))}
      />
      <Stack spacing={0.5} sx={{ mt: 2, alignItems: 'flex-start' }}>
        {c.accounts.map((a) => <Typography key={`${a.network} ${a.handle}`} variant="body2">{networkName(a.network)}: {a.handle}</Typography>)}
        {c.website && <Away href={c.website}>Open its website</Away>}
        {c.mapsUrl && <Away href={c.mapsUrl}>Open it on the map</Away>}
        {c.note && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{c.note}</Typography>}
      </Stack>
    </Card>
  );
}

function FiguresTab({ figures }: Readonly<{ figures: Figure[] }>) {
  if (figures.length === 0) return <Empty>No figures yet. Refresh it, or write down what its pages show.</Empty>;
  return (
    <Stack spacing={2}>
      <Card><TrendChart title="Followers" {...series(figures, 'followers')} /></Card>
      <Card><TrendChart title="Rating" {...series(figures, 'rating')} /></Card>
    </Stack>
  );
}

function PagesTab({ detail: { pages, competitor } }: Readonly<{ detail: Detail }>) {
  if (pages.length === 0) return <Empty>{competitor.website ? 'No pages yet. Refresh it with a web search connected.' : 'Add its website first.'}</Empty>;
  return (
    <Card>
      <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {pages.map((p) => (
          <li key={p.link}>
            <Away href={p.link}>{p.title || p.link}</Away>
            <Typography variant="body2">{p.snippet}</Typography>
            <Typography variant="caption" color="text.secondary">First seen {formatDateTime(p.firstSeen!)}</Typography>
          </li>
        ))}
      </Stack>
    </Card>
  );
}

const Passed = ({ ok, who }: Readonly<{ ok: boolean; who: string }>) => <StatusChip label={`${who}: ${ok ? 'yes' : 'no'}`} tone={ok ? 'good' : 'warn'} />;

/** Twelve things visitors and search engines look for, on its first page and on ours. */
function WebsiteTab({ detail: { site, competitor: c }, busy, onCheck }: Readonly<{ detail: Detail; busy: boolean; onCheck?: () => void }>) {
  const button = onCheck && <Button variant="outlined" disabled={busy} onClick={onCheck}>{site ? 'Check again' : 'Check the website'}</Button>;
  if (!site) {
    return (
      <Stack spacing={1.5} sx={{ alignItems: 'center' }}>
        <Empty>{c.website ? 'The website was not checked yet. An owner or admin can do it.' : 'Add its website first.'}</Empty>
        {button}
      </Stack>
    );
  }
  return (
    <Card title={`${site.score} of 100`} action={button}>
      <Stack spacing={1.5}>
        <Typography variant="body2" color="text.secondary">
          {`Checked ${formatDateTime(site.at)}. `}
          {!c.own && (site.own === null ? 'Check your own website too, to see both next to each other.' : `Your own website: ${site.own} of 100.`)}
        </Typography>
        <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
          {site.checks.map((k) => (
            <li key={k.key}>
              <Stack direction="row" spacing={1} useFlexGap sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="subtitle2">{k.label}</Typography>
                <Passed ok={k.ok} who={c.name} />
                {k.own !== null && <Passed ok={k.own} who="You" />}
              </Stack>
              <Typography variant="body2" color="text.secondary">{k.advice}</Typography>
            </li>
          ))}
        </Stack>
      </Stack>
    </Card>
  );
}

const PROFILE = [['positioning', 'How it presents itself'], ['audience', 'Whom it speaks to'], ['prices', 'Prices'], ['tone', 'How it sounds'], ['offers', 'What it offers now']] as const;

function AnalysisTab({ analyses }: Readonly<{ analyses: Analysis[] }>) {
  if (analyses.length === 0) return <Empty>No analysis yet. AI reads the figures and compares it with you.</Empty>;
  return (
    <Stack spacing={2}>
      {analyses.map((a) => (
        <Card key={a.id} title={formatDateTime(a.createdAt)} action={<StatusChip label={`Score then: ${formatValue(a.score, 'number')}`} />}>
          <Stack spacing={1.5}>
            <Typography variant="body1">{a.summary}</Typography>
            {([['What it does well', a.strengths], ['Where it is weak', a.weaknesses], ['Your chance', a.opportunities]] as const).filter(([, l]) => l.length > 0).map(([title, items]) => (
              <Box key={title}>
                <Typography variant="subtitle2">{title}</Typography>
                <Box component="ul" sx={{ m: 0, pl: 2.5 }}>{items.map((i) => <li key={i}><Typography variant="body2">{i}</Typography></li>)}</Box>
              </Box>
            ))}
            {PROFILE.filter(([key]) => a.profile?.[key]).map(([key, title]) => (
              <Box key={key}>
                <Typography variant="subtitle2">{title}</Typography>
                <Typography variant="body2">{a.profile![key]}</Typography>
              </Box>
            ))}
          </Stack>
        </Card>
      ))}
    </Stack>
  );
}
