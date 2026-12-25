/** A site in several languages: their addresses, how much is translated, the AI for what is missing, and every text to write by hand. */
import { formatDateTime, JobProgressCard, request, StatusChip, useApi, useJobs, withQuery, type Job } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Pagination from '@mui/material/Pagination';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useDeferredValue, useEffect, useRef, useState } from 'react';
import { siteApi, type SiteLanguages, type SiteText, type SiteTexts } from '../api.ts';
import { Choice, Field, Loaded, many, Nothing, useAct, useSite } from '../common.tsx';

const STATES = [['missing', 'Not translated'], ['translated', 'Translated'], ['all', 'All']] as const;

export function Languages({ site }: Readonly<{ site: string }>) {
  const { org } = useSite();
  const state = useApi<SiteLanguages>(siteApi(org, `sites/${encodeURIComponent(site)}/languages`));
  return (
    <Loaded state={state}>
      {(data) => (data.markets.length === 0
        ? <Nothing>This site is in {data.main.name} only. Add languages under “Also shown in” in the site's settings.</Nothing>
        : <Overview site={site} data={data} reload={state.reload} />)}
    </Loaded>
  );
}

function Overview({ site, data, reload }: Readonly<{ site: string; data: SiteLanguages; reload: () => void }>) {
  const { org, admin } = useSite();
  const act = useAct();
  const jobs = useJobs({ kind: 'translate-site', mine: false, pageSize: 5 });
  const running = jobs.active.filter((j) => (j.params as { site?: string } | undefined)?.site === site);
  const before = useRef(0);
  // The numbers and texts are new once the AI is done.
  useEffect(() => {
    if (before.current > 0 && running.length === 0) reload();
    before.current = running.length;
  }, [running.length, reload]);
  const at = siteApi(org, `sites/${encodeURIComponent(site)}/languages`);
  const look = () => act(() => request(`${at}/look`, { method: 'POST' }), { done: 'The pages are read again' }).then((ok) => { if (ok) reload(); });
  const translate = () => act(() => request<Job>(`${at}/translate`, { method: 'POST', body: {} }).then(jobs.track), {
    done: 'AI has started. Visitors see each text as soon as it is ready.',
    ask: { title: 'Translate with AI?', message: 'AI translates every text that has no translation yet. It uses your AI credit. Texts people wrote stay as they are.', confirmLabel: 'Translate' },
  });
  const missing = data.languages.reduce((n, l) => n + l.missing, 0);
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="body2" sx={{ flex: '1 1 260px' }}>
          Written in {data.main.name}. {data.lookedAt ? `${many(data.texts, 'text', 'texts')} on the live pages, read ${formatDateTime(data.lookedAt)}.` : 'Its texts are not read yet.'}
          {data.auto ? ' AI translates new texts by itself, every hour.' : ''}
        </Typography>
        <Button onClick={() => void look()}>Read the pages again</Button>
        {admin && data.languages.length > 0 && (
          <Button variant="contained" disabled={running.length > 0 || (data.lookedAt !== null && missing === 0)} onClick={() => void translate()}>Translate with AI</Button>
        )}
      </Stack>
      {running.map((job) => <JobProgressCard key={job.id} job={job} onCancel={jobs.cancel} />)}
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', sm: '1fr 1fr', lg: 'repeat(3, 1fr)' }, gap: 1.5 }}>
        {data.markets.map((m) => <Market key={m.market} market={m} data={data} />)}
      </Box>
      {data.languages.length === 0
        ? <Alert severity="info">These are countries of the same language, so there is nothing to translate.</Alert>
        : <Texts key={data.lookedAt} at={at} data={data} onSaved={reload} />}
    </Stack>
  );
}

function Market({ market: m, data }: Readonly<{ market: SiteLanguages['markets'][number]; data: SiteLanguages }>) {
  const l = data.languages.find((x) => m.market.split('-')[0] === x.language);
  const done = !l || (data.lookedAt !== null && l.missing === 0);
  return (
    <Paper variant="outlined" component="section" aria-label={m.name} sx={{ p: 2 }}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
        <Typography variant="h3" component="h2" sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>{m.name}</Typography>
        <StatusChip label={done ? 'Complete' : `${l.translated} of ${data.texts}`} tone={done ? 'good' : 'warn'} />
      </Stack>
      <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>
        {m.url ? <Link href={m.url} target="_blank" rel="noopener noreferrer">{m.url}</Link> : m.path}
      </Typography>
      {l && l.byPeople > 0 && <Typography variant="caption" color="text.secondary">{many(l.byPeople, 'text', 'texts')} written by people</Typography>}
    </Paper>
  );
}

function Texts({ at, data, onSaved }: Readonly<{ at: string; data: SiteLanguages; onSaved: () => void }>) {
  const [language, setLanguage] = useState(data.languages[0]!.language);
  const [shown, setShown] = useState('missing');
  const [q, setQ] = useState('');
  const [page, setPage] = useState(1);
  const words = useDeferredValue(q.trim());
  const change = (set: (v: string) => void) => (v: string) => { set(v); setPage(1); };
  const query = new URLSearchParams({ state: shown === 'all' ? '' : shown, q: words, page: String(page) });
  const state = useApi<SiteTexts>(withQuery(`${at}/${language}`, query.toString()));
  const saved = () => { state.reload(); onSaved(); };
  return (
    <Stack spacing={1.5} component="section" aria-label="Texts of the site">
      <Stack direction={{ xs: 'column', sm: 'row' }} sx={{ gap: 1 }}>
        <Choice label="Language" value={language} onChange={change(setLanguage)} options={data.languages.map((l) => [l.language, l.name] as const)} />
        <Choice label="Show" value={shown} onChange={change(setShown)} options={STATES} />
        <Field label="Search texts" value={q} onChange={change(setQ)} type="search" />
      </Stack>
      <Loaded state={state}>
        {(list) => (list.items.length === 0 ? <Nothing>{data.lookedAt ? 'No texts here.' : 'Read the pages first.'}</Nothing> : (
          <>
            {list.items.map((t) => <OneText key={`${language}-${t.id}-${t.at}`} at={`${at}/${language}/${t.id}`} text={t} language={language} onSaved={saved} />)}
            {list.total > list.pageSize && <Pagination count={Math.ceil(list.total / list.pageSize)} page={page} onChange={(_, n) => setPage(n)} sx={{ alignSelf: 'center' }} />}
          </>
        ))}
      </Loaded>
    </Stack>
  );
}

function OneText({ at, text: t, language, onSaved }: Readonly<{ at: string; text: SiteText; language: string; onSaved: () => void }>) {
  const act = useAct();
  const [words, setWords] = useState(t.translation ?? '');
  const save = () => act(() => request(at, { method: 'PUT', body: { translation: words } }), { done: words.trim() ? 'Saved. Visitors see it now.' : 'The text is shown as it was written.' })
    .then((ok) => { if (ok) onSaved(); });
  const who = t.by === 'ai' ? 'By AI' : `By ${t.by}`;
  return (
    <Paper variant="outlined" component="article" aria-label={t.text} sx={{ p: 1.5 }}>
      <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 1.5, alignItems: 'start' }}>
        <Box sx={{ minWidth: 0 }}>
          <Typography sx={{ overflowWrap: 'anywhere' }}>{t.text}</Typography>
          <Typography variant="caption" color="text.secondary">On {t.path}{t.at ? `. ${who}, ${formatDateTime(t.at)}` : ''}</Typography>
        </Box>
        <Stack direction="row" sx={{ gap: 1, alignItems: 'start' }}>
          <TextField label="Translation" value={words} onChange={(e) => setWords(e.target.value)} multiline fullWidth slotProps={{ htmlInput: { lang: language, dir: 'auto' } }} />
          <Button disabled={words.trim() === (t.translation ?? '')} onClick={() => void save()}>Save</Button>
        </Stack>
      </Box>
    </Paper>
  );
}
