import Search from '@mui/icons-material/Search';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import InputAdornment from '@mui/material/InputAdornment';
import LinearProgress from '@mui/material/LinearProgress';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { usePortal } from '../context.ts';
import { useDebounced, useParam } from '../hooks.ts';
import { t, tn } from '../i18n/texts.ts';
import { SectionHeader } from '../sections/SectionHeader.tsx';
import { Marked } from './GlobalSearch.tsx';
import { rowsOf, type Row } from './searchApi.ts';
import { MIN_QUERY, usePortalSearch } from './usePortalSearch.ts';

/** The words to mark in the results. */
const wordsOf = (query: string) => query.trim().toLowerCase().split(/\s+/).filter(Boolean);

function Hit({ row, words }: Readonly<{ row: Row; words: readonly string[] }>) {
  const hit = row.hit;
  const link = (children: React.ReactNode) => (row.external
    ? <Link href={row.href} underline="hover" sx={{ fontWeight: 600 }}>{children}</Link>
    : <Link component={RouterLink} to={row.href} underline="hover" sx={{ fontWeight: 600 }}>{children}</Link>);
  return (
    <Box component="li" sx={{ listStyle: 'none', py: 1.25, '& + &': { borderTop: 1, borderColor: 'divider' } }}>
      {link(<Marked text={row.title} words={words} />)}
      <Typography variant="caption" color="text.secondary" component="div">
        {row.where}{hit?.via ? ` · ${t('linked to {{record}}', { record: hit.via })}` : ''}
      </Typography>
      {hit && hit.matches.map((m) => (
        <Typography key={m.field} variant="body2" component="div" sx={{ overflowWrap: 'anywhere' }}>
          <Box component="span" sx={{ color: 'text.secondary', mr: 0.75 }}>{m.label}:</Box><Marked text={m.text} words={words} />
        </Typography>
      ))}
      {!hit && row.snippet && <Typography variant="body2" color="text.secondary">{row.snippet}</Typography>}
    </Box>
  );
}

/** Every result of a search over the organization's portals, by portal (`/o/:org/global-search?q=`). */
export function SearchPage({ title }: Readonly<{ title?: string }>) {
  const { session, org } = usePortal();
  const [param, setParam] = useParam('q');
  const [text, setText] = useState(param ?? '');
  const query = useDebounced(text, 300);
  const [only, setOnly] = useState<string | null>(null);
  useEffect(() => setParam(query.trim() || null), [query]); // eslint-disable-line react-hooks/exhaustive-deps
  const { states, loading, searched } = usePortalSearch(session, org, query, { limit: 100 });
  const words = useMemo(() => wordsOf(query), [query]);
  const lists = states.map((state) => ({ state, rows: rowsOf(state, org, session.portal.id) })).filter((l) => l.rows.length > 0);
  const shown = lists.filter((l) => only === null || l.state.app.id === only);
  const failed = states.filter((s) => s.status === 'failed').map((s) => s.app.name);

  return (
    <Stack spacing={2}>
      <SectionHeader title={title ?? t('Search results')} description={t('Everything you can open in {{org}}, from every portal.', { org: org.name })} />
      <TextField
        autoFocus fullWidth value={text} onChange={(event) => setText(event.target.value)} placeholder={t('Search every portal')}
        slotProps={{ htmlInput: { 'aria-label': t('Search') }, input: { startAdornment: <InputAdornment position="start"><Search fontSize="small" /></InputAdornment> } }}
      />
      {loading && <LinearProgress aria-label={t('Searching')} sx={{ height: 2 }} />}
      {lists.length > 0 && (
        <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }} role="group" aria-label={t('Portals')}>
          <Chip label={t('All')} color={only === null ? 'primary' : 'default'} onClick={() => setOnly(null)} />
          {lists.map(({ state, rows }) => (
            <Chip key={state.app.id} label={`${state.app.name} (${rows.length})`} color={only === state.app.id ? 'primary' : 'default'} onClick={() => setOnly(state.app.id)} />
          ))}
        </Box>
      )}
      {searched && !loading && lists.length === 0 && <Typography color="text.secondary">{t('Nothing matches “{{search}}” in any portal you can open here.', { search: query.trim() })}</Typography>}
      {!searched && <Typography color="text.secondary">{tn(MIN_QUERY, 'Type at least {{count}} letter to search.', 'Type at least {{count}} letters to search.')}</Typography>}
      {shown.map(({ state, rows }) => (
        <Paper key={state.app.id} variant="outlined" sx={{ p: 2 }}>
          <Typography variant="h2" sx={{ mb: 0.5 }}>{state.app.name}</Typography>
          {state.answer?.truncated && <Typography variant="caption" color="text.secondary">{t('There are more; use more words to narrow it.')}</Typography>}
          <Box component="ul" sx={{ m: 0, p: 0 }}>{rows.map((row) => <Hit key={row.key} row={row} words={words} />)}</Box>
        </Paper>
      ))}
      {failed.length > 0 && <Typography variant="caption" color="warning.main" role="status">{t('Did not answer in time: {{portals}}.', { portals: failed.join(', ') })}</Typography>}
    </Stack>
  );
}
