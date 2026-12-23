import Apps from '@mui/icons-material/Apps';
import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Close from '@mui/icons-material/Close';
import Description from '@mui/icons-material/DescriptionOutlined';
import History from '@mui/icons-material/History';
import Search from '@mui/icons-material/Search';
import SubdirectoryArrowRight from '@mui/icons-material/SubdirectoryArrowRight';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import CircularProgress from '@mui/material/CircularProgress';
import Dialog from '@mui/material/Dialog';
import IconButton from '@mui/material/IconButton';
import InputAdornment from '@mui/material/InputAdornment';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import TextField from '@mui/material/TextField';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyEvent, type MouseEvent, type ReactNode } from 'react';
import { Link as RouterLink, useNavigate } from 'react-router-dom';
import { errorMessage } from '../api.ts';
import { sectionPath } from '../context.ts';
import { useDebounced } from '../hooks.ts';
import { t, tn } from '../i18n/texts.ts';
import { appUrl } from '../shell/AppLauncher.tsx';
import { theme as baseTheme, tokens } from '../theme.ts';
import type { Section, Session, SessionOrg } from '../types.ts';
import { forgetSearches, groupsOf, marked, recentSearches, rememberSearch, type Group } from './results.ts';
import { ask, keywords, pickSources, searchAll, type Asked, type Row } from './searchApi.ts';
import { MIN_QUERY, usePortalSearch } from './usePortalSearch.ts';

/** The address of the page with every result (`/o/:org/global-search?q=`). */
export const SEARCH_SECTION = 'global-search';
export const searchPage = (org: string, query: string) => `${sectionPath(org, SEARCH_SECTION)}?q=${encodeURIComponent(query)}`;

type Mode = 'search' | 'ai';
type Thinking =
  | { phase: 'idle' }
  | { phase: 'searching'; question: string }
  | { phase: 'thinking'; question: string; rows: Row[] }
  | { phase: 'done'; question: string; rows: Row[]; asked: Asked }
  | { phase: 'empty'; question: string }
  | { phase: 'error'; question: string; rows: Row[]; message: string };

const ICONS = { page: SubdirectoryArrowRight, record: Description, portal: Apps } as const;

/** A text with the words the person typed marked. */
export function Marked({ text, words }: Readonly<{ text: string; words: readonly string[] }>) {
  return (
    <>
      {marked(text, words).map((part, i) => (part.hit
        ? <Box component="mark" key={i} sx={{ bgcolor: tokens.accentSoft, color: 'inherit', borderRadius: 0.5, px: 0.25 }}>{part.text}</Box>
        : part.text))}
    </>
  );
}

type RowProps = Readonly<{ row: Row; words: readonly string[]; id: string; active: boolean; onOpen: (event: MouseEvent, row: Row) => void; onHover: () => void }>;

/** One result: a link that is an option of the list (so it opens in a new tab too), chosen with the arrow keys from the search box. */
function ResultRow({ row, words, id, active, onOpen, onHover }: RowProps) {
  const Icon = ICONS[row.kind];
  return (
    <Box component="li" role="presentation" sx={{ listStyle: 'none' }}>
      <Box
        component="a" role="option" id={id} aria-selected={active} onMouseMove={onHover} href={row.href} tabIndex={-1} onClick={(event: MouseEvent) => onOpen(event, row)}
        sx={{
          display: 'flex', alignItems: 'center', gap: 1.5, px: 1.5, py: 1, minHeight: 52, borderRadius: 1, color: 'text.primary', textDecoration: 'none',
          bgcolor: active ? tokens.accentSoft : 'transparent', '&:hover': { bgcolor: tokens.accentSoft },
        }}
      >
        <Icon fontSize="small" sx={{ color: 'text.secondary', flexShrink: 0 }} aria-hidden />
        <Box sx={{ minWidth: 0, flexGrow: 1 }}>
          <Typography variant="body2" sx={{ fontWeight: 600 }} noWrap><Marked text={row.title} words={words} /></Typography>
          {(row.snippet || row.where) && (
            <Typography variant="caption" color="text.secondary" component="div" noWrap>
              {row.where && <Box component="span" sx={{ mr: 1 }}>{row.where}</Box>}
              {row.hit?.via && <Box component="span" sx={{ mr: 1 }}>{t('linked to {{record}}', { record: row.hit.via })}</Box>}
              <Marked text={row.snippet} words={words} />
            </Typography>
          )}
        </Box>
        {row.external && <Chip size="small" variant="outlined" label={row.portalName} sx={{ flexShrink: 0, display: { xs: 'none', sm: 'inline-flex' } }} />}
      </Box>
    </Box>
  );
}

/** The sections of the open portal and the other apps, for a search box with nothing typed yet. */
function jumpTo(sections: readonly Section[], org: SessionOrg, session: Session): Group[] {
  const here = session.apps.find((a) => a.id === session.portal.id);
  const pages: Row[] = sections.filter((s) => s.kind !== 'overview').slice(0, 10).map((s) => ({
    key: `page/${s.id}`, kind: 'page', title: s.label, where: [session.portal.name, s.group].filter(Boolean).join(' › '), snippet: '',
    portalId: session.portal.id, portalName: here?.name ?? session.portal.name, href: sectionPath(org.slug, s.id), external: false, score: 0,
  }));
  const apps: Row[] = session.apps.filter((a) => org.portals.includes(a.id) && a.id !== session.portal.id).slice(0, 8).map((app) => ({
    key: `app/${app.id}`, kind: 'portal', title: app.name, where: '', snippet: app.summary, portalId: app.id, portalName: app.name, href: appUrl(app, org), external: true, score: 0,
  }));
  return [
    { id: 'pages', title: t('Pages of {{portal}}', { portal: session.portal.name }), rows: pages, more: 0 },
    { id: 'apps', title: t('Other apps'), rows: apps, more: 0 },
  ].filter((g) => g.rows.length > 0);
}

/** [1] in an answer is a link to the record it names. */
function Cited({ text, rows }: Readonly<{ text: string; rows: readonly Row[] }>) {
  return (
    <>
      {text.split(/(\[\d+\])/).map((part, i) => {
        const row = /^\[(\d+)\]$/.test(part) ? rows[Number(part.slice(1, -1)) - 1] : undefined;
        return row
          ? <Link key={i} href={row.href} aria-label={t('Source {{n}}: {{title}}', { n: part.slice(1, -1), title: row.title })} sx={{ fontWeight: 600, mx: 0.25 }}>{part}</Link>
          : <span key={i}>{part}</span>;
      })}
    </>
  );
}

type AnswerProps = Readonly<{ state: Thinking; onAsk: (question: string) => void; onOpen: (event: MouseEvent, row: Row) => void }>;

/** The AI's answer under the question: what it says, the records it used, and what to ask next. */
function AiResult({ state, onAsk, onOpen }: AnswerProps) {
  if (state.phase === 'idle') {
    return <Typography color="text.secondary" variant="body2" sx={{ p: 2 }}>{t('Ask in your own words, for example “which leads still need a follow-up?”. The answer comes from the records of every portal you can open here, and names the ones it used.')}</Typography>;
  }
  if (state.phase === 'searching' || state.phase === 'thinking') {
    return (
      <Box sx={{ p: 2, display: 'flex', alignItems: 'center', gap: 1.5 }} role="status">
        <CircularProgress size={18} aria-hidden />
        <Typography variant="body2">{state.phase === 'searching' ? t('Searching every portal…') : tn(state.rows.length, 'Reading {{count}} record…', 'Reading {{count}} records…')}</Typography>
      </Box>
    );
  }
  if (state.phase === 'empty') return <Alert severity="info" sx={{ m: 2 }}>{t('No record in any portal fits this question, so there is nothing to answer from. Try other words.')}</Alert>;
  const rows = state.rows;
  const used = state.phase === 'done' ? state.asked.sources.map((n) => rows[n]).filter((r): r is Row => !!r) : [];
  return (
    <Box sx={{ p: 2, display: 'flex', flexDirection: 'column', gap: 1.5 }}>
      {state.phase === 'error' && <Alert severity="warning">{t('The AI could not answer: {{message}}', { message: state.message })} {t('These are the records that fit.')}</Alert>}
      {state.phase === 'done' && (
        <Paper variant="outlined" sx={{ p: 2 }}>
          <Typography component="p" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }} data-testid="ai-answer"><Cited text={state.asked.answer} rows={rows} /></Typography>
          <Typography variant="caption" color="text.secondary" component="p" sx={{ mt: 1 }}>{t('An AI wrote this from the records below. Check the records before you act on it.')}</Typography>
        </Paper>
      )}
      {state.phase === 'done' && state.asked.followUps.length > 0 && (
        <Box sx={{ display: 'flex', gap: 1, flexWrap: 'wrap' }} role="group" aria-label={t('Ask next')}>
          {state.asked.followUps.map((q) => <Chip key={q} label={q} onClick={() => onAsk(q)} variant="outlined" />)}
        </Box>
      )}
      <Typography variant="overline" component="h3" color="text.secondary">{used.length > 0 ? t('Records it used') : t('Records read')}</Typography>
      <Box component="ul" sx={{ m: 0, p: 0 }}>
        {(used.length > 0 ? used : rows).slice(0, 12).map((row) => (
          <Box component="li" key={row.key} sx={{ listStyle: 'none' }}>
            <Link href={row.href} onClick={(event: MouseEvent) => onOpen(event, row)} underline="hover" sx={{ display: 'block', py: 0.5 }}>
              {row.title} <Typography component="span" variant="caption" color="text.secondary">{row.where}</Typography>
            </Link>
          </Box>
        ))}
      </Box>
    </Box>
  );
}

type PaletteProps = Readonly<{ session: Session; org: SessionOrg; sections: readonly Section[]; initial: Mode; onClose: () => void }>;

/** The search box with its results: one list over every portal, or the AI's answer. */
function Palette({ session, org, sections, initial, onClose }: PaletteProps) {
  const navigate = useNavigate();
  const fullScreen = useMediaQuery(baseTheme.breakpoints.down('sm'), { noSsr: true });
  const [mode, setMode] = useState<Mode>(initial);
  const [text, setText] = useState('');
  const [active, setActive] = useState(0);
  const [ai, setAi] = useState<Thinking>({ phase: 'idle' });
  const [recent, setRecent] = useState(recentSearches);
  const controller = useRef<AbortController | null>(null);
  const query = useDebounced(text, 250);
  const normal = mode === 'search';
  const { states, loading, searched } = usePortalSearch(session, org, normal ? query : '');
  const words = useMemo(() => text.trim().toLowerCase().split(/\s+/).filter(Boolean), [text]);
  const typed = text.trim().length >= MIN_QUERY;
  const groups = useMemo(
    () => (normal && typed ? groupsOf(states, org, session.apps, session.portal.id, query) : normal ? jumpTo(sections, org, session) : []),
    [normal, typed, states, org, session, query, sections],
  );
  const rows = useMemo(() => groups.flatMap((g) => g.rows), [groups]);
  const optionId = (i: number) => `global-search-option-${i}`;
  useEffect(() => setActive(0), [groups]);
  useEffect(() => () => controller.current?.abort(), []);

  const open = useCallback((event: MouseEvent, row: Row) => {
    rememberSearch(text);
    if (!row.external && !event.metaKey && !event.ctrlKey) {
      event.preventDefault();
      navigate(row.href);
    }
    onClose();
  }, [text, navigate, onClose]);

  const run = useCallback(async (question: string) => {
    const wanted = question.trim();
    if (wanted.length < 3) return;
    controller.current?.abort();
    const stop = new AbortController();
    controller.current = stop;
    setText(wanted);
    rememberSearch(wanted);
    setAi({ phase: 'searching', question: wanted });
    const words = keywords(wanted);
    const found = await searchAll(session.apps, org, session.portal.id, words.length > 0 ? words.join(' ') : wanted, { mode: 'any', limit: 10 }, stop.signal, () => undefined);
    if (stop.signal.aborted) return;
    const sources = pickSources(found, org, session.portal.id);
    if (sources.length === 0) {
      setAi({ phase: 'empty', question: wanted });
      return;
    }
    setAi({ phase: 'thinking', question: wanted, rows: sources });
    try {
      const asked = await ask(org.slug, wanted, sources);
      if (!stop.signal.aborted) setAi({ phase: 'done', question: wanted, rows: sources, asked });
    } catch (error) {
      if (!stop.signal.aborted) setAi({ phase: 'error', question: wanted, rows: sources, message: errorMessage(error) });
    }
  }, [session, org]);

  const choose = (next: Mode | null) => {
    if (!next || next === mode) return;
    controller.current?.abort();
    setMode(next);
    setAi({ phase: 'idle' });
  };

  const onKey = (event: ReactKeyEvent) => {
    if (normal && rows.length > 0 && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
      event.preventDefault();
      setActive((i) => (i + (event.key === 'ArrowDown' ? 1 : rows.length - 1)) % rows.length);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      if (!normal) void run(text);
      else if (rows.length > 0) document.getElementById(optionId(active))?.click();
      else if (typed) {
        rememberSearch(text);
        navigate(searchPage(org.slug, text.trim()));
        onClose();
      }
    }
  };

  const failed = states.filter((s) => s.status === 'failed').map((s) => s.app.name);
  const total = states.reduce((n, s) => n + (s.answer?.records.length ?? 0), 0);
  const asked = states.filter((s) => s.status !== 'skipped').length;
  const intel = session.apps.find((a) => a.id === 'intel' && org.portals.includes('intel') && a.id !== session.portal.id);
  let index = -1;

  return (
    <Dialog
      open onClose={onClose} fullScreen={fullScreen} fullWidth maxWidth="md"
      sx={{ '& .MuiDialog-container': { alignItems: { sm: 'flex-start' } } }} slotProps={{ paper: { 'aria-label': t('Search everything'), sx: { mt: { sm: '8vh' }, maxHeight: { sm: '80vh' } } } }}
    >
      <Box sx={{ p: 1.5, display: 'flex', flexDirection: 'column', gap: 1, borderBottom: 1, borderColor: 'divider' }}>
        <Box sx={{ display: 'flex', gap: 1, alignItems: 'center' }}>
          <TextField
            autoFocus fullWidth value={text} onChange={(event) => setText(event.target.value)} onKeyDown={onKey}
            placeholder={normal ? t('Search every portal: people, leads, orders, pages…') : t('Ask a question about your organization')}
            slotProps={{
              htmlInput: {
                role: 'combobox', 'aria-label': normal ? t('Search') : t('Question'), 'aria-expanded': normal && rows.length > 0, 'aria-controls': normal ? 'global-search-list' : undefined,
                'aria-activedescendant': normal && rows.length > 0 ? optionId(active) : undefined, 'aria-autocomplete': 'list', autoComplete: 'off',
              },
              input: {
                startAdornment: <InputAdornment position="start">{normal ? <Search fontSize="small" /> : <AutoAwesome fontSize="small" color="primary" />}</InputAdornment>,
                endAdornment: text && (
                  <InputAdornment position="end">
                    <IconButton size="small" aria-label={t('Clear')} onClick={() => { setText(''); setAi({ phase: 'idle' }); }}><Close fontSize="small" /></IconButton>
                  </InputAdornment>
                ),
              },
            }}
          />
          <Tooltip title={t('Close')}><IconButton aria-label={t('Close search')} onClick={onClose}><Close /></IconButton></Tooltip>
        </Box>
        <Box sx={{ display: 'flex', alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
          <ToggleButtonGroup exclusive size="small" value={mode} onChange={(_, next: Mode | null) => choose(next)} aria-label={t('Kind of search')}>
            <ToggleButton value="search"><Search fontSize="small" sx={{ mr: 0.5 }} aria-hidden />{t('Search')}</ToggleButton>
            <ToggleButton value="ai"><AutoAwesome fontSize="small" sx={{ mr: 0.5 }} aria-hidden />{t('Ask AI')}</ToggleButton>
          </ToggleButtonGroup>
          {!normal && <Button variant="contained" onClick={() => void run(text)} disabled={text.trim().length < 3 || ai.phase === 'searching' || ai.phase === 'thinking'}>{t('Ask')}</Button>}
          <Typography variant="caption" color="text.secondary" role="status" aria-live="polite" sx={{ ml: 'auto' }}>
            {normal && typed && loading && tn(asked, 'Searching {{count}} portal…', 'Searching {{count}} portals…')}
            {normal && typed && !loading && searched && (total === 0 ? tn(asked, 'Nothing found in {{count}} portal.', 'Nothing found in {{count}} portals.') : tn(total, '{{count}} record found.', '{{count}} records found.'))}
          </Typography>
        </Box>
      </Box>

      <Box sx={{ overflowY: 'auto', flexGrow: 1, minHeight: { sm: 200 }, p: normal ? 1 : 0 }}>
        {normal ? (
          <>
            {!typed && recent.length > 0 && (
              <Box sx={{ px: 1, pb: 1, display: 'flex', gap: 1, flexWrap: 'wrap', alignItems: 'center' }} role="group" aria-label={t('Recent searches')}>
                <History fontSize="small" sx={{ color: 'text.secondary' }} aria-hidden />
                {recent.map((r) => <Chip key={r} label={r} size="small" onClick={() => setText(r)} />)}
                <Button size="small" onClick={() => { forgetSearches(); setRecent([]); }}>{t('Clear recent')}</Button>
              </Box>
            )}
            <Box component="ul" role="listbox" id="global-search-list" aria-label={t('Results')} sx={{ m: 0, p: 0 }}>
              {groups.map((group) => (
                <Box component="li" key={group.id} role="presentation" sx={{ listStyle: 'none', mb: 1 }}>
                  <Typography variant="overline" component="div" color="text.secondary" sx={{ px: 1.5, lineHeight: 2 }}>{group.title}</Typography>
                  <Box component="ul" role="group" aria-label={group.title} sx={{ m: 0, p: 0 }}>
                    {group.rows.map((row) => {
                      index += 1;
                      const mine = index;
                      return <ResultRow key={row.key} row={row} words={words} id={optionId(mine)} active={mine === active} onOpen={open} onHover={() => setActive(mine)} />;
                    })}
                  </Box>
                  {group.more > 0 && <Typography variant="caption" color="text.secondary" sx={{ px: 1.5 }}>{tn(group.more, '{{count}} more in the full results', '{{count}} more in the full results')}</Typography>}
                </Box>
              ))}
            </Box>
            {typed && !loading && searched && rows.length === 0 && (
              <Typography color="text.secondary" variant="body2" sx={{ p: 2 }}>{t('Nothing matches “{{search}}” in any portal you can open here. Try fewer or other words, or ask the AI.', { search: text.trim() })}</Typography>
            )}
            {failed.length > 0 && <Typography variant="caption" color="warning.main" sx={{ px: 1.5 }} role="status">{t('Did not answer in time: {{portals}}.', { portals: failed.join(', ') })}</Typography>}
          </>
        ) : <AiResult state={ai} onAsk={(q) => void run(q)} onOpen={open} />}
      </Box>

      <Box sx={{ px: 1.5, py: 1, borderTop: 1, borderColor: 'divider', display: 'flex', gap: 2, alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="caption" color="text.secondary" sx={{ display: { xs: 'none', sm: 'block' } }}>{t('↑ ↓ to choose · Enter to open · Esc to close')}</Typography>
        <Box sx={{ ml: 'auto', display: 'flex', gap: 2 }}>
          {intel && <Link href={appUrl(intel, org)} variant="caption">{t('Research deeper in {{portal}}', { portal: intel.name })}</Link>}
          {normal && typed && <Link component={RouterLink} to={searchPage(org.slug, text.trim())} onClick={() => { rememberSearch(text); onClose(); }} variant="caption">{t('See all results')}</Link>}
        </Box>
      </Box>
    </Dialog>
  );
}

type Props = Readonly<{ session: Session; org: SessionOrg; sections?: readonly Section[] }>;

/** The header's search: one box over every portal of the organization (Ctrl+K), with an AI mode that answers in words. */
export function GlobalSearch({ session, org, sections = [] }: Props) {
  const [mode, setMode] = useState<Mode | null>(null);
  useEffect(() => {
    const on = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setMode((current) => current ?? 'search');
      }
    };
    window.addEventListener('keydown', on);
    return () => window.removeEventListener('keydown', on);
  }, []);
  const label = t('Search everything');
  const shortcut: ReactNode = <Box component="kbd" aria-hidden sx={{ ml: 'auto', px: 0.75, borderRadius: 0.5, border: 1, borderColor: 'divider', fontFamily: tokens.font, fontSize: '0.75rem', color: 'text.secondary' }}>Ctrl K</Box>;
  return (
    <Box data-tour="search" sx={{ flexGrow: { xs: 0, md: 1 }, minWidth: 0, display: 'flex', justifyContent: { xs: 'flex-end', md: 'center' }, px: { md: 2 } }}>
      <Tooltip title={label}>
        <IconButton aria-label={label} aria-haspopup="dialog" onClick={() => setMode('search')} sx={{ display: { xs: 'inline-flex', md: 'none' } }}><Search fontSize="small" /></IconButton>
      </Tooltip>
      <Button
        variant="outlined" color="inherit" aria-label={label} aria-keyshortcuts="Control+K Meta+K" aria-haspopup="dialog" onClick={() => setMode('search')} startIcon={<Search fontSize="small" />}
        sx={{ display: { xs: 'none', md: 'flex' }, width: '100%', maxWidth: 460, justifyContent: 'flex-start', color: 'text.secondary', borderColor: 'divider', fontWeight: 400, textTransform: 'none' }}
      >
        <Box component="span" sx={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{label}</Box>
        {shortcut}
      </Button>
      {mode && <Palette session={session} org={org} sections={sections} initial={mode} onClose={() => setMode(null)} />}
    </Box>
  );
}
