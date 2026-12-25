/**
 * The React (MUI) renderer of SDUI screens, in the website theme of @dashapp/platform-ui (light and dark). One
 * component per node type, in a registry a portal can extend; unknown types render nothing.
 */
import { errorMessage, formatValue, Loading, Problem, qrSvg, TrendChart, tokens, uploadTo } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import CircularProgress from '@mui/material/CircularProgress';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogContentText from '@mui/material/DialogContentText';
import DialogTitle from '@mui/material/DialogTitle';
import Divider from '@mui/material/Divider';
import InputAdornment from '@mui/material/InputAdornment';
import LinearProgress from '@mui/material/LinearProgress';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Snackbar from '@mui/material/Snackbar';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import SearchIcon from '@mui/icons-material/Search';
import SendIcon from '@mui/icons-material/Send';
import CheckCircleIcon from '@mui/icons-material/CheckCircle';
import RadioButtonUncheckedIcon from '@mui/icons-material/RadioButtonUnchecked';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ComponentType, type ReactNode } from 'react';
import { ActionRunner, conditionSignals, errorText, evaluate, resolve, signalsIn, startFeed, type ActionHost } from './runtime.ts';
import { isObject, parseScreen, SIGNAL_REF, type Action, type ChatThread, type Condition, type Json, type JsonObject, type ListItem, type ListPage, type Node, type Screen, type SignalBatch, type Tone } from './schema.ts';
import { asText, SignalBus, SignalStore, useSignal, useSignals } from './signals.ts';

// ---------- context ----------

export type Sdui = {
  store: SignalStore;
  bus: SignalBus;
  run: (actions: Action[] | undefined, event?: Json) => Promise<void>;
  get: <T>(url: string) => Promise<T>;
  registry: Registry;
};

const SduiContext = createContext<Sdui | null>(null);

export function useSdui(): Sdui {
  const v = useContext(SduiContext);
  if (!v) throw new Error('useSdui must be used inside an SDUI screen');
  return v;
}

export type NodeProps = Readonly<{ node: Node }>;
export type Registry = Record<string, ComponentType<NodeProps>>;

const str = (v: unknown, fallback = ''): string => (typeof v === 'string' ? v : fallback);
const num = (v: unknown, fallback = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);
const list = <T,>(v: unknown): T[] => (Array.isArray(v) ? (v as T[]) : []);
/** A share from 0 to 1 as a whole percentage; the server may round a little past the end. */
const percent = (v: number): number => Math.round(Math.min(1, Math.max(0, v)) * 100);
const nodes = (v: unknown): Node[] => list<Node>(v).filter((n) => isObject(n) && typeof n.type === 'string');
/** Phones, and tablets that are used with a finger: what people tap is 44px high there. */
const TOUCH = '@media (max-width: 599.95px), (pointer: coarse)';

type Option = { value: string; label: string };

export const toneColor = (tone: unknown): string => {
  switch (tone) {
    case 'success': return tokens.success;
    case 'warning': return tokens.warning;
    case 'error': return tokens.error;
    case 'info': return tokens.violet;
    case 'accent': return tokens.accentText;
    default: return tokens.textSecondary;
  }
};

// Mixed into the card's colour, not into what lies behind: green and amber text on the grey page would be too faint.
const toneBg = (tone: unknown): string => {
  switch (tone) {
    case 'success': return 'color-mix(in srgb, var(--dash-success) 12%, var(--dash-card))';
    case 'warning': return 'color-mix(in srgb, var(--dash-warning) 14%, var(--dash-card))';
    case 'error': return 'color-mix(in srgb, var(--dash-error) 12%, var(--dash-card))';
    case 'info': return tokens.violetSoft;
    case 'accent': return tokens.accentSoft;
    default: return tokens.raised;
  }
};

const severity = (tone: unknown): 'success' | 'info' | 'warning' | 'error' =>
  tone === 'success' || tone === 'warning' || tone === 'error' ? tone : 'info';

// ---------- the tree ----------

/** Renders a node when its `visibleWhen` holds; re-checks only when the signals it reads change. */
export function SduiNode({ node }: NodeProps) {
  const { store, registry } = useSdui();
  const names = useMemo(() => conditionSignals(node.visibleWhen), [node.visibleWhen]);
  useSignals(store, names);
  if (!evaluate(node.visibleWhen, store)) return null;
  const C = registry[node.type];
  if (!C) return null;
  return <C node={node} />;
}

function Children({ of }: Readonly<{ of: unknown }>) {
  return <>{nodes(of).map((n, i) => <SduiNode key={n.id ?? i} node={n} />)}</>;
}

function useEnabled(c: Condition | undefined): boolean {
  const { store } = useSdui();
  const names = useMemo(() => conditionSignals(c), [c]);
  useSignals(store, names);
  return evaluate(c, store);
}

// ---------- layout ----------

/** The server's gaps are those of a phone; like every space of the theme they grow with the screen. */
const gapOf = (node: Node, fallback: number): number => num(node.gap, fallback) / 8;

function Column({ node }: NodeProps) {
  return <Stack sx={{ gap: gapOf(node, 16), minWidth: 0 }}><Children of={node.children} /></Stack>;
}

const isField = (n: Node): boolean => n.type === 'textField' || n.type === 'select';

/** How a child shares its row: fields of a wrapping row fill it side by side, badges and buttons keep their width. */
function shareOf(row: Node, n: Node): string {
  const grow = n.grow ? 1 : 0;
  if (row.wrap && isField(n)) return `${grow + 1} 1 200px`;
  return `${grow} ${n.type === 'badge' || n.type === 'button' ? 0 : 1} auto`;
}

/** Side by side; on a phone every row wraps, so nothing is wider than the screen. A hidden child leaves no gap. */
function Row({ node }: NodeProps) {
  const children = nodes(node.children);
  return (
    <Stack direction="row" sx={{ gap: gapOf(node, 8), alignItems: children.some(isField) ? 'flex-start' : 'center', flexWrap: node.wrap ? 'wrap' : { xs: 'wrap', sm: 'nowrap' }, minWidth: 0, '& > :empty': { display: 'none' } }}>
      {children.map((n, i) => (
        <Box key={n.id ?? i} sx={{ minWidth: 0, maxWidth: '100%', flex: shareOf(node, n) }}><SduiNode node={n} /></Box>
      ))}
    </Stack>
  );
}

function Grid({ node }: NodeProps) {
  return (
    <Box sx={{ display: 'grid', gap: gapOf(node, 12), gridTemplateColumns: `repeat(auto-fill, minmax(min(100%, ${num(node.min, 220)}px), 1fr))` }}>
      <Children of={node.children} />
    </Box>
  );
}

function CardNode({ node }: NodeProps) {
  return (
    <Paper variant="outlined" sx={{ p: 2, minWidth: 0 }}>
      {typeof node.title === 'string' && <Typography variant="h2" component="h2" sx={{ mb: 1.5 }}>{node.title}</Typography>}
      <Stack sx={{ gap: 2 }}><Children of={node.children} /></Stack>
    </Paper>
  );
}

function Section({ node }: NodeProps) {
  return (
    <Box component="section" sx={{ minWidth: 0 }}>
      <Stack direction="row" sx={{ alignItems: 'center', gap: 1, mb: 1.5, flexWrap: 'wrap' }}>
        <Typography variant="h2" component="h2" sx={{ flexGrow: 1 }}>{str(node.title)}</Typography>
        <Children of={node.actions} />
      </Stack>
      <Stack sx={{ gap: 2 }}><Children of={node.children} /></Stack>
    </Box>
  );
}

// ---------- display ----------

/** A long word, link or reference breaks instead of pushing the page wider than the screen. */
const WRAP = { overflowWrap: 'anywhere' } as const;

function Text({ node }: NodeProps) {
  const text = str(node.text);
  switch (node.style) {
    case 'title': return <Typography variant="h1" component="h1" sx={WRAP}>{text}</Typography>;
    case 'heading': return <Typography variant="h2" component="h2" sx={WRAP}>{text}</Typography>;
    case 'caption': return <Typography variant="body2" color="text.secondary" sx={WRAP}>{text}</Typography>;
    case 'label': return <Typography variant="caption" color="text.secondary" sx={{ ...WRAP, textTransform: 'uppercase', letterSpacing: '0.04em' }}>{text}</Typography>;
    case 'mono': return <Typography sx={{ ...WRAP, fontFamily: tokens.mono, fontSize: '0.8125rem' }}>{text}</Typography>;
    default: return <Typography variant="body1" sx={{ ...WRAP, whiteSpace: 'pre-wrap' }}>{text}</Typography>;
  }
}

export function ToneBadge({ text, tone }: Readonly<{ text: string; tone: unknown }>) {
  return <Chip size="small" label={text} sx={{ bgcolor: toneBg(tone), color: toneColor(tone), fontWeight: 600, maxWidth: '100%' }} />;
}

function BadgeNode({ node }: NodeProps) {
  return <ToneBadge text={str(node.text)} tone={node.tone} />;
}

/** A picture in a frame that keeps its place while it loads, and says what it would have shown when it does not come. */
const PICTURE_URL = /^(https:\/\/|\/api\/)/;

function ImageNode({ node }: NodeProps) {
  const url = str(node.url);
  return <Picture key={url} url={url} node={node} />;
}

function Picture({ url, node }: NodeProps & Readonly<{ url: string }>) {
  const [failed, setFailed] = useState(!PICTURE_URL.test(url));
  const ratio = num(node.ratio);
  const alt = str(node.alt);
  return (
    <Box sx={{ width: '100%', aspectRatio: ratio > 0 ? ratio : 4 / 3, borderRadius: 2, overflow: 'hidden', bgcolor: tokens.raised, display: 'grid', placeItems: 'center' }}>
      {failed
        ? <Typography variant="body2" color="text.secondary" sx={{ ...WRAP, p: 2, textAlign: 'center' }}>{alt}</Typography>
        : <Box component="img" src={url} alt={alt} loading="lazy" referrerPolicy="no-referrer" onError={() => setFailed(true)} sx={{ width: '100%', height: '100%', minHeight: 0, objectFit: node.fit === 'contain' ? 'contain' : 'cover' }} />}
    </Box>
  );
}

/** The code as a picture, or null when the text is too long for one. */
function qrPicture(text: string): string | null {
  try {
    return `data:image/svg+xml,${encodeURIComponent(qrSvg(text))}`;
  } catch {
    return null;
  }
}

/** A QR code, black on white in every theme, with its label under it; a text that is too long for one is written out. */
function QrNode({ node }: NodeProps) {
  const text = str(node.text);
  const label = str(node.label);
  const code = useMemo(() => qrPicture(text), [text]);
  return (
    <Stack sx={{ gap: 1, alignItems: 'center', textAlign: 'center' }}>
      {code ? <Box component="img" src={code} alt={label} sx={{ width: 240, maxWidth: '100%', borderRadius: 1 }} /> : <Typography variant="body2" sx={WRAP}>{text}</Typography>}
      <Typography variant="body2" color="text.secondary" aria-hidden={!!code} sx={WRAP}>{label}</Typography>
    </Stack>
  );
}

function Kpi({ node }: NodeProps) {
  const { run } = useSdui();
  const click = list<Action>(node.onClick);
  const toned = !!node.tone && node.tone !== 'neutral';
  // Only text in here: the tile is a button when it opens something.
  return (
    <Paper
      variant="outlined"
      {...(click.length ? { component: 'button', type: 'button', onClick: () => void run(click) } : {})}
      sx={{ p: 2, minWidth: 0, display: 'flex', flexDirection: 'column', alignItems: 'flex-start', gap: 0.25, textAlign: 'left', width: '100%', font: 'inherit', ...WRAP, borderLeft: toned ? `3px solid ${toneColor(node.tone)}` : undefined, ...(click.length && { cursor: 'pointer', '&:hover': { bgcolor: tokens.hover } }) }}
    >
      <Typography component="span" variant="caption" color="text.secondary">{str(node.label)}</Typography>
      <Typography component="span" sx={{ fontSize: '1.5rem', fontWeight: 650, lineHeight: 1.3, color: toned ? toneColor(node.tone) : 'text.primary' }}>{str(node.value)}</Typography>
      {typeof node.hint === 'string' && <Typography component="span" variant="caption" color="text.secondary">{node.hint}</Typography>}
    </Paper>
  );
}

/** What is left of a progress bar is grey: in a tint of the accent, 0% looked like all done. */
const TRACK = tokens.borderStrong;

function ProgressNode({ node }: NodeProps) {
  const value = percent(num(node.value));
  return (
    <Box>
      <LinearProgress variant="determinate" value={value} aria-label={str(node.label, `${value}%`)} sx={{ height: 8, borderRadius: 4, bgcolor: TRACK }} />
      {typeof node.label === 'string' && <Typography variant="caption" color="text.secondary">{node.label}</Typography>}
    </Box>
  );
}

function KeyValue({ node }: NodeProps) {
  return (
    <Box component="dl" sx={{ m: 0, display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(min(100%, 180px), 1fr))', gap: 1.5 }}>
      {list<{ label: string; value: string }>(node.items).map((i, n) => (
        <Box key={n} sx={{ minWidth: 0 }}>
          <Typography component="dt" variant="caption" color="text.secondary">{i.label}</Typography>
          <Typography component="dd" variant="body2" sx={{ m: 0, overflowWrap: 'anywhere' }}>{i.value || '—'}</Typography>
        </Box>
      ))}
    </Box>
  );
}

function Chart({ node }: NodeProps) {
  const series = list<{ label: string; data: number[] }>(node.series).map((s, i) => ({ key: `s${i}`, label: s.label, data: s.data }));
  const format = node.format === 'currency' || node.format === 'percent' ? node.format : 'number';
  return <TrendChart title={str(node.title, series.map((s) => s.label).join(', '))} type={node.kind === 'line' ? 'line' : 'bar'} axis="category" labels={list<string>(node.labels)} series={series} format={format} currency={str(node.currency) || undefined} height={220} />;
}

function Funnel({ node }: NodeProps) {
  const steps = list<{ label: string; value: number; note?: string | null }>(node.steps);
  const top = Math.max(1, ...steps.map((s) => s.value));
  return (
    <Stack sx={{ gap: 1.5 }} role="list">
      {steps.map((s) => (
        <Box key={s.label} role="listitem">
          <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 1 }}>
            <Typography variant="body2">{s.label}</Typography>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{formatValue(s.value, 'number')}{s.note ? <Typography component="span" variant="caption" color="text.secondary"> · {s.note}</Typography> : null}</Typography>
          </Stack>
          <Box sx={{ height: 10, borderRadius: 1, bgcolor: tokens.raised, overflow: 'hidden' }}>
            <Box sx={{ height: '100%', width: `${(s.value / top) * 100}%`, bgcolor: tokens.violet, transition: 'width .3s' }} />
          </Box>
        </Box>
      ))}
    </Stack>
  );
}

function Timeline({ node }: NodeProps) {
  const { run } = useSdui();
  const items = list<Record<string, unknown>>(node.items);
  return (
    <Stack component="ol" sx={{ m: 0, p: 0, listStyle: 'none', gap: 0 }}>
      {items.map((i, n) => (
        <Stack key={n} component="li" direction="row" sx={{ gap: 1.5, alignItems: 'flex-start', py: 1.5, borderBottom: n < items.length - 1 ? `1px solid ${tokens.border}` : 'none' }}>
          {i.done ? <CheckCircleIcon titleAccess="Done" fontSize="small" sx={{ color: tokens.success, mt: 0.25 }} /> : <RadioButtonUncheckedIcon titleAccess="Not done" fontSize="small" sx={{ color: toneColor(i.tone), mt: 0.25 }} />}
          <Box sx={{ flexGrow: 1, minWidth: 0, ...WRAP }}>
            <Typography variant="body2" sx={{ fontWeight: 600 }}>{str(i.title)}</Typography>
            {typeof i.subtitle === 'string' && <Typography variant="caption" color="text.secondary">{i.subtitle}</Typography>}
          </Box>
          {typeof i.actionLabel === 'string' && <Button size="small" aria-label={`${i.actionLabel}: ${str(i.title)}`} onClick={() => void run(list<Action>(i.onClick))} sx={{ flexShrink: 0 }}>{i.actionLabel}</Button>}
        </Stack>
      ))}
    </Stack>
  );
}

/** A standing note on the page: only an error interrupts what a screen reader is saying. */
function BannerNode({ node }: NodeProps) {
  return <Alert severity={severity(node.tone)} role={node.tone === 'error' ? 'alert' : 'status'} variant="outlined" sx={WRAP}>{str(node.text)}</Alert>;
}

function EmptyNode({ node }: NodeProps) {
  return (
    <Box sx={{ py: 3, textAlign: 'center' }}>
      <Typography variant="body1" sx={{ fontWeight: 600 }}>{str(node.title)}</Typography>
      <Typography variant="body2" color="text.secondary">{str(node.text)}</Typography>
    </Box>
  );
}

function LinkNode({ node }: NodeProps) {
  const { run } = useSdui();
  return <Link component="button" type="button" underline="hover" onClick={() => void run(list<Action>(node.onClick))} sx={{ alignSelf: 'flex-start', fontSize: '0.9375rem', textAlign: 'left', '&&': { display: 'inline-flex', alignItems: 'center', minHeight: 32, [TOUCH]: { minHeight: 44, minWidth: 44 } } }}>{str(node.text)}</Link>;
}

// ---------- input ----------

function useFieldError(node: Node): string {
  const { store } = useSdui();
  const errors = useSignal(store, typeof node.errors === 'string' ? node.errors : undefined);
  return isObject(errors) && typeof node.field === 'string' ? asText((errors as Record<string, Json>)[node.field]) : '';
}

/** A field's error under it, read out when it appears. */
const errorProps = (error: string) => ({ error: !!error, helperText: error || undefined });
const errorSlot = (error: string) => ({ formHelperText: error ? { role: 'alert' } : undefined });

function TextFieldNode({ node }: NodeProps) {
  const { store } = useSdui();
  const bind = str(node.bind);
  const value = useSignal(store, bind);
  const error = useFieldError(node);
  const enabled = useEnabled(node.enabledWhen);
  return (
    <TextField
      label={str(node.label)}
      value={asText(value)}
      onChange={(e) => store.set(bind, e.target.value)}
      {...errorProps(error)}
      type={node.inputType === 'number' || node.inputType === 'date' || node.inputType === 'email' ? node.inputType : 'text'}
      multiline={!!node.multiline}
      minRows={node.multiline ? 3 : undefined}
      disabled={!enabled}
      fullWidth
      slotProps={{ ...errorSlot(error), inputLabel: node.inputType === 'date' ? { shrink: true } : undefined }}
    />
  );
}

function SelectNode({ node }: NodeProps) {
  const { store } = useSdui();
  const bind = str(node.bind);
  const value = useSignal(store, bind);
  const error = useFieldError(node);
  const enabled = useEnabled(node.enabledWhen);
  return (
    <TextField select label={str(node.label)} value={asText(value)} onChange={(e) => store.set(bind, e.target.value)} {...errorProps(error)} slotProps={errorSlot(error)} disabled={!enabled} fullWidth>
      {list<Option>(node.options).map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

/** A picture for a `capture` node: a phone's browser opens the camera, a computer asks for a file. */
function CaptureNode({ node }: NodeProps) {
  const { store } = useSdui();
  const bind = str(node.bind);
  const done = isObject(useSignal(store, bind));
  const refusal = useFieldError(node);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const send = async (file: File) => {
    setBusy(true);
    setProblem('');
    try {
      store.set(bind, await uploadTo(str(node.url), file));
    } catch (e) {
      setProblem(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const error = problem || (done ? '' : refusal);
  return (
    <Box>
      <Button component="label" variant="outlined" disabled={busy} startIcon={done ? <CheckCircleIcon /> : undefined}>
        {str(node.label)}
        <input type="file" accept="image/*" capture="environment" hidden onChange={(e) => { const file = e.target.files?.[0]; e.target.value = ''; if (file) void send(file); }} />
      </Button>
      {error && <Typography role="alert" variant="body2" color="error" sx={{ mt: 0.5 }}>{error}</Typography>}
    </Box>
  );
}

function ButtonNode({ node }: NodeProps) {
  const { store, run } = useSdui();
  const busy = useSignal(store, typeof node.busy === 'string' ? node.busy : undefined) === true;
  const enabled = useEnabled(node.enabledWhen);
  const variant = node.variant === 'secondary' ? 'outlined' : node.variant === 'text' ? 'text' : 'contained';
  return (
    <Button
      variant={variant}
      color={node.variant === 'danger' ? 'error' : 'primary'}
      disabled={!enabled || busy}
      aria-busy={busy || undefined}
      onClick={() => void run(list<Action>(node.onClick))}
      startIcon={busy ? <CircularProgress size={14} color="inherit" aria-hidden /> : undefined}
      sx={{ alignSelf: 'flex-start', maxWidth: '100%' }}
    >
      {str(node.label)}
    </Button>
  );
}

function TabsNode({ node }: NodeProps) {
  const { store } = useSdui();
  const bind = str(node.bind);
  const value = asText(useSignal(store, bind));
  const tabs = list<{ id: string; label: string }>(node.tabs);
  return (
    <Tabs aria-label="Views" value={tabs.some((t) => t.id === value) ? value : false} onChange={(_, v: string) => store.set(bind, v)} variant="scrollable" allowScrollButtonsMobile sx={{ borderBottom: `1px solid ${tokens.border}` }}>
      {tabs.map((t) => <Tab key={t.id} value={t.id} label={t.label} />)}
    </Tabs>
  );
}

// ---------- data ----------

/** Re-runs `load` when an event signal in `refreshOn` fires. */
function useRefreshOn(node: Node, load: () => void) {
  const { bus } = useSdui();
  const key = list<string>(node.refreshOn).join('|');
  const ref = useRef(load);
  ref.current = load;
  useEffect(() => (key ? bus.on(key.split('|'), () => ref.current()) : undefined), [bus, key]);
}

function ListNode({ node }: NodeProps) {
  const { store, get } = useSdui();
  const source = isObject(node.source) ? node.source : {};
  const url = str(source.url);
  const params = isObject(source.params) ? (source.params as JsonObject) : {};
  const search = isObject(node.search) ? (node.search as { bind: string; placeholder?: string }) : null;
  const filters = list<Filter>(node.filters);
  useSignals(store, signalsIn(params));
  const query = JSON.stringify(resolve(params, store));
  const pageSize = num(node.pageSize, 25);
  const [items, setItems] = useState<ListItem[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState(1);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState<{ error: Error; page: number } | null>(null);
  const rows = useRef<HTMLUListElement>(null);
  const firstNew = useRef<number | null>(null);
  const latest = useRef(0);

  const load = useCallback(async (p: number) => {
    // Typing and filtering start a request before the last one has answered: only the newest answer counts.
    const turn = ++latest.current;
    setLoading(true);
    setFailed(null);
    const q = new URLSearchParams();
    for (const [k, v] of Object.entries(JSON.parse(query) as JsonObject)) if (v !== null && v !== '') q.set(k, asText(v));
    q.set('page', String(p));
    q.set('pageSize', String(pageSize));
    try {
      const answer = await get<ListPage>(`${url}?${q.toString()}`);
      if (turn !== latest.current) return;
      setItems((before) => {
        firstNew.current = p > 1 ? before.length : null;
        return p > 1 ? [...before, ...answer.items] : answer.items;
      });
      setTotal(answer.total);
      setPage(p);
    } catch (e) {
      if (turn !== latest.current) return;
      setFailed({ error: e as Error, page: p });
    }
    setLoading(false);
  }, [url, query, pageSize, get]);

  useEffect(() => { void load(1); }, [load]);
  useRefreshOn(node, () => void load(1));

  // "Load more" goes away while it loads: whoever pressed it goes on at the first new row, not at the top of the page.
  useEffect(() => {
    const at = firstNew.current;
    firstNew.current = null;
    if (at !== null && document.activeElement === document.body) (rows.current?.children[at] as HTMLElement | undefined)?.focus();
  }, [items]);

  return (
    <Stack sx={{ gap: 2 }} aria-busy={loading}>
      {(search || filters.length > 0) && (
        <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap' }}>
          {search && <SearchBox bind={search.bind} label={search.placeholder ?? 'Search'} />}
          {filters.map((f) => <ListFilter key={f.bind} filter={f} />)}
        </Stack>
      )}
      {failed && <Problem error={failed.error} retry={() => void load(failed.page)} />}
      {!failed && !loading && items.length === 0 && <Typography variant="body2" color="text.secondary" role="status" sx={{ py: 2 }}>{str(node.empty, 'Nothing here yet.')}</Typography>}
      {items.length > 0 && (
        <Paper ref={rows} variant="outlined" component="ul" sx={{ m: 0, p: 0, listStyle: 'none', overflow: 'hidden' }}>
          {items.map((item, i) => (
            <Box component="li" key={item.id} tabIndex={-1} sx={{ borderTop: i ? `1px solid ${tokens.border}` : 'none', '&:focus-visible': { outlineOffset: -2 } }}>
              <ListRow item={item} />
            </Box>
          ))}
        </Paper>
      )}
      {loading && <Loading />}
      {!loading && !failed && items.length < total && <Button onClick={() => void load(page + 1)} sx={{ alignSelf: 'center' }}>Load more ({total - items.length})</Button>}
    </Stack>
  );
}

/** The small picture of a row; its place stays when it does not come. */
function Thumb({ url }: Readonly<{ url: string }>) {
  const [failed, setFailed] = useState(!PICTURE_URL.test(url));
  return (
    <Box component="span" sx={{ width: 48, height: 48, flexShrink: 0, borderRadius: 1, overflow: 'hidden', bgcolor: tokens.raised }}>
      {!failed && <Box component="img" src={url} alt="" loading="lazy" referrerPolicy="no-referrer" onError={() => setFailed(true)} sx={{ display: 'block', width: '100%', height: '100%', objectFit: 'cover' }} />}
    </Box>
  );
}

/** One row of a list: a button when it opens something, so only text is in it. */
function ListRow({ item }: Readonly<{ item: ListItem }>) {
  const { run } = useSdui();
  const opens = !!item.onClick?.length;
  const progress = typeof item.progress === 'number' ? percent(item.progress) : null;
  return (
    <Box
      {...(opens ? { component: 'button', type: 'button', onClick: () => void run(item.onClick) } : {})}
      sx={{ all: 'unset', boxSizing: 'border-box', display: 'flex', gap: 1.5, alignItems: 'center', width: '100%', minHeight: 56, px: 2, py: 1.5, '&:focus-visible': { outline: `2px solid ${tokens.focus}`, outlineOffset: -2 }, ...(opens && { cursor: 'pointer', '&:hover': { bgcolor: tokens.hover } }) }}
    >
      {item.image && <Thumb key={item.image} url={item.image} />}
      <Box component="span" sx={{ flexGrow: 1, minWidth: 0, ...WRAP, '& > *': { display: 'block' } }}>
        <Typography component="span" variant="body2" sx={{ fontWeight: 600 }}>{item.title}</Typography>
        {item.subtitle && <Typography component="span" variant="caption" color="text.secondary">{item.subtitle}</Typography>}
        {!!item.meta?.length && <Typography component="span" variant="caption" color="text.secondary">{item.meta.join(' · ')}</Typography>}
        {progress !== null && <LinearProgress variant="determinate" value={progress} sx={{ mt: 0.75, height: 4, borderRadius: 2, maxWidth: 240, bgcolor: TRACK }} aria-label={`${progress}%`} />}
      </Box>
      {(item.trailing || item.badge) && (
        <Stack component="span" sx={{ alignItems: 'flex-end', gap: 0.5, flexShrink: 0, maxWidth: '45%', textAlign: 'right', ...WRAP }}>
          {item.trailing && <Typography component="span" variant="body2" sx={{ fontWeight: 600 }}>{item.trailing}</Typography>}
          {item.badge && <ToneBadge text={item.badge.text} tone={item.badge.tone} />}
        </Stack>
      )}
    </Box>
  );
}

/** The search box writes its signal after a pause, so typing does not fetch on every key. */
function SearchBox({ bind, label }: Readonly<{ bind: string; label: string }>) {
  const { store } = useSdui();
  const [term, setTerm] = useState(() => asText(store.get(bind)));
  useEffect(() => {
    const t = setTimeout(() => store.set(bind, term), 300);
    return () => clearTimeout(t);
  }, [term, bind, store]);
  return (
    <TextField
      value={term}
      onChange={(e) => setTerm(e.target.value)}
      placeholder={label}
      slotProps={{ input: { startAdornment: <InputAdornment position="start"><SearchIcon fontSize="small" /></InputAdornment> }, htmlInput: { 'aria-label': label } }}
      sx={{ flex: '1 1 220px' }}
    />
  );
}

type Filter = { bind: string; label: string; options: Option[] };

function ListFilter({ filter }: Readonly<{ filter: Filter }>) {
  const { store } = useSdui();
  const value = asText(useSignal(store, filter.bind));
  return (
    <TextField select label={filter.label} value={value} onChange={(e) => store.set(filter.bind, e.target.value)} sx={{ flex: { xs: '1 1 160px', sm: '0 1 200px' } }}>
      {filter.options.map((o) => <MenuItem key={o.value} value={o.value}>{o.label}</MenuItem>)}
    </TextField>
  );
}

function formatAt(at: string): string {
  const d = new Date(at);
  return Number.isNaN(d.getTime()) ? at : d.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

function Chat({ node }: NodeProps) {
  const { get } = useSdui();
  const url = str(isObject(node.source) ? node.source.url : '');
  const send = isObject(node.send) ? (node.send as Send) : null;
  const [thread, setThread] = useState<ChatThread | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const log = useRef<HTMLDivElement>(null);
  const load = useCallback(async () => {
    try {
      setThread(await get<ChatThread>(url));
      setError(null);
    } catch (e) {
      setError(e as Error);
    }
  }, [get, url]);
  useEffect(() => { void load(); }, [load]);
  useRefreshOn(node, () => void load());
  // The newest message is at the end: scroll the conversation there, never the page around it.
  useEffect(() => { log.current!.scrollTop = log.current!.scrollHeight; }, [thread?.messages.length]);
  const closed = thread?.canSend === false;
  return (
    <Paper variant="outlined" sx={{ display: 'flex', flexDirection: 'column', minHeight: 260 }}>
      <Stack ref={log} tabIndex={0} sx={{ gap: 2, p: 2, flexGrow: 1, maxHeight: 520, overflowY: 'auto', '&:focus-visible': { outlineOffset: -2 } }} role="log" aria-live="polite" aria-label="Conversation">
        {error && <Problem error={error} retry={() => void load()} />}
        {!thread && !error && <Loading />}
        {thread?.messages.map((m) => (
          <Box key={m.id} sx={{ alignSelf: m.mine ? 'flex-end' : 'flex-start', maxWidth: '85%' }}>
            <Typography variant="caption" color="text.secondary" sx={{ display: 'block', mb: 0.5, textAlign: m.mine ? 'right' : 'left' }}>
              {m.mine ? 'You' : m.authorName}{m.role === 'team' && !m.mine ? ' · DashApp team' : ''} · {formatAt(m.at)}
            </Typography>
            <Box sx={{ px: 1.5, py: 1, borderRadius: 2, bgcolor: m.mine ? tokens.button : tokens.raised, color: m.mine ? tokens.onButton : tokens.text, whiteSpace: 'pre-wrap', ...WRAP, fontSize: '0.9375rem', lineHeight: 1.5 }}>{m.body}</Box>
          </Box>
        ))}
      </Stack>
      {send && !closed && <Composer send={send} placeholder={str(node.placeholder, 'Write a message')} sent={load} />}
      {closed && <Typography variant="body2" color="text.secondary" sx={{ p: 2, borderTop: `1px solid ${tokens.border}` }}>This conversation is closed.</Typography>}
    </Paper>
  );
}

type Send = { url: string; bind: string; busy?: string };

/** Writes a message: Enter sends, Shift+Enter starts a new line. */
function Composer({ send, placeholder, sent }: Readonly<{ send: Send; placeholder: string; sent: () => void }>) {
  const { store, run } = useSdui();
  const draft = asText(useSignal(store, send.bind));
  const busy = useSignal(store, send.busy) === true;
  const input = useRef<HTMLTextAreaElement>(null);
  const submit = () => {
    if (!draft.trim()) return;
    // The button goes off once the message is sent: the next one is typed here.
    input.current!.focus();
    void run([{ type: 'request', method: 'POST', url: send.url, body: { body: `${SIGNAL_REF}${send.bind}` }, busy: send.busy, onSuccess: [{ type: 'set', signal: send.bind, value: '' }] }]).then(sent);
  };
  return (
    <Stack direction="row" component="form" onSubmit={(e) => { e.preventDefault(); submit(); }} sx={{ gap: 1, p: 1.5, borderTop: `1px solid ${tokens.border}`, alignItems: 'flex-end' }}>
      <TextField
        inputRef={input}
        value={draft}
        onChange={(e) => store.set(send.bind, e.target.value)}
        // While an input method composes a word (Hindi, Japanese), Enter only accepts the word.
        onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); submit(); } }}
        placeholder={placeholder}
        multiline
        maxRows={6}
        fullWidth
        slotProps={{ htmlInput: { 'aria-label': 'Message' } }}
      />
      <Button type="submit" variant="contained" disabled={busy || !draft.trim()} aria-busy={busy || undefined} aria-label="Send" sx={{ minWidth: 44 }}>
        {busy ? <CircularProgress size={16} color="inherit" aria-hidden /> : <SendIcon fontSize="small" />}
      </Button>
    </Stack>
  );
}

export const defaultRegistry: Registry = {
  column: Column,
  row: Row,
  grid: Grid,
  card: CardNode,
  section: Section,
  text: Text,
  badge: BadgeNode,
  image: ImageNode,
  qr: QrNode,
  kpi: Kpi,
  progress: ProgressNode,
  keyValue: KeyValue,
  chart: Chart,
  funnel: Funnel,
  timeline: Timeline,
  list: ListNode,
  textField: TextFieldNode,
  select: SelectNode,
  capture: CaptureNode,
  button: ButtonNode,
  tabs: TabsNode,
  chat: Chat,
  banner: BannerNode,
  empty: EmptyNode,
  divider: () => <Divider />,
  link: LinkNode,
};

// ---------- the screen ----------

export type Fetcher = ActionHost['fetch'];

export type SduiScreenProps = Readonly<{
  /** `GET` base of the screens: the route is appended (`/api/o/acme/client/screens`). */
  screensUrl: string;
  route: string;
  /** The long-poll endpoint of server signals; leave out for no live updates. */
  signalsUrl?: string;
  fetcher: Fetcher;
  navigate: (route: string) => void;
  back?: () => void;
  switchOrg?: (org: string) => void;
  registry?: Registry;
  /** Called with each loaded screen (to set the page title). */
  onScreen?: (screen: Screen) => void;
}>;

/** Shares a page of this website or another one with the browser's own sheet, or copies its address. What to say then. */
async function shared(text: string, page: string): Promise<{ text: string; tone: Tone } | null> {
  const url = new URL(page, window.location.origin);
  if (url.protocol !== 'https:' && url.origin !== window.location.origin) return null;
  try {
    if (navigator.share) {
      await navigator.share({ text, url: url.href });
      return null;
    }
    await navigator.clipboard.writeText(`${text}\n${url.href}`);
    return { text: 'Link copied', tone: 'success' };
  } catch (e) {
    // Closing the sheet is no failure.
    if (e instanceof DOMException && e.name === 'AbortError') return null;
    return { text: 'This could not be shared. Try again.', tone: 'error' };
  }
}

type Confirming = { title: string; text: string; label: string; done: (ok: boolean) => void };

/** Loads and renders the screen at `route`, runs its actions and listens to server signals while open. */
export function SduiScreen({ screensUrl, route, signalsUrl, fetcher, navigate, back, switchOrg, registry, onScreen }: SduiScreenProps) {
  const store = useMemo(() => new SignalStore(), []);
  const bus = useMemo(() => new SignalBus(), []);
  const [screen, setScreen] = useState<Screen | null>(null);
  const [error, setError] = useState<Error | null>(null);
  const [toast, setToast] = useState<{ text: string; tone: Tone; key: number } | null>(null);
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [tick, setTick] = useState(0);
  const loaded = useRef<string | null>(null);
  const region = useRef<HTMLDivElement>(null);
  const moved = useRef(false);
  const quiet = useRef(false);

  const get = useCallback(async <T,>(url: string): Promise<T> => {
    const a = await fetcher('GET', url, undefined).catch(() => ({ ok: false, status: 0, data: null }));
    if (!a.ok) throw new Error(errorText(a.status, a.data));
    return a.data as T;
  }, [fetcher]);

  const host = useMemo<ActionHost>(() => ({
    fetch: fetcher,
    navigate,
    back: back ?? (() => window.history.back()),
    reload: () => setTick((t) => t + 1),
    toast: (text, tone) => setToast({ text, tone, key: Date.now() }),
    // Same tab: a payment page returns here when done, and a browser blocks a new tab opened after a request.
    openUrl: (url) => { if (/^https:\/\//.test(url)) window.location.assign(url); },
    share: (text, url) => void shared(text, url).then((said) => { if (said) setToast({ ...said, key: Date.now() }); }),
    switchOrg: switchOrg ?? (() => {}),
    confirm: (title, text, label) => new Promise<boolean>((done) => setConfirming({ title, text, label, done })),
  }), [fetcher, navigate, back, switchOrg]);
  const runner = useMemo(() => new ActionRunner(store, bus, host), [store, bus, host]);
  const run = useCallback((todo: Action[] | undefined, event: Json = null) => runner.run(todo, event), [runner]);

  useEffect(() => {
    let live = true;
    const byItself = quiet.current;
    quiet.current = false;
    setError(null);
    get<unknown>(`${screensUrl}/${route}`)
      .then((value) => {
        if (!live) return;
        const s = parseScreen(value);
        const before = loaded.current;
        store.seed(s.state ?? {}, before === route);
        loaded.current = route;
        setScreen(s);
        moved.current = before !== null && before !== route;
        onScreen?.(s);
      })
      // What is shown stays when only a refresh nobody asked for failed: the next one may work.
      .catch((e: Error) => live && (!byItself || loaded.current !== route) && setError(e));
    return () => { live = false; };
  }, [get, screensUrl, route, tick, store]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!screen?.refresh) return;
    const timer = setInterval(() => {
      if (document.hidden) return;
      quiet.current = true;
      setTick((t) => t + 1);
    }, screen.refresh * 1000);
    return () => clearInterval(timer);
  }, [screen]);

  // What was pressed to come to another screen is gone: go on at the new one, which a screen reader then names.
  useEffect(() => {
    if (moved.current && document.activeElement === document.body) region.current!.focus({ preventScroll: true });
    moved.current = false;
  }, [screen]);

  // The screen's own handlers of server signals (`on`).
  useEffect(() => {
    const on = screen?.on ?? {};
    const offs = Object.entries(on).map(([key, todo]) => bus.on([key], (_, data) => void runner.run(todo, data)));
    return () => offs.forEach((off) => off());
  }, [screen, bus, runner]);

  useEffect(() => {
    if (!signalsUrl) return;
    const feed = startFeed(signalsUrl, bus, (url) => get<SignalBatch>(url));
    return () => feed.stop();
  }, [signalsUrl, bus, get]);

  const value = useMemo<Sdui>(() => ({ store, bus, run, get, registry: { ...defaultRegistry, ...registry } }), [store, bus, run, get, registry]);

  const answer = (question: Confirming, yes: boolean) => {
    setConfirming(null);
    question.done(yes);
  };

  let body: ReactNode;
  if (error) body = <Problem error={error} retry={() => setTick((t) => t + 1)} />;
  else if (!screen || loaded.current !== route) body = <Loading />;
  else body = <SduiNode node={screen.root} />;

  return (
    <SduiContext.Provider value={value}>
      <Box ref={region} tabIndex={-1} role="group" aria-label={screen?.title} sx={{ minWidth: 0, outline: 'none' }}>{body}</Box>
      {toast && (
        <Snackbar open key={toast.key} autoHideDuration={toast.tone === 'error' ? 10_000 : 5000} onClose={(_, reason) => { if (reason !== 'clickaway') setToast(null); }} anchorOrigin={{ vertical: 'bottom', horizontal: 'center' }}>
          <Alert severity={severity(toast.tone)} variant="filled" onClose={() => setToast(null)}>{toast.text}</Alert>
        </Snackbar>
      )}
      {confirming && (
        <Dialog open onClose={() => answer(confirming, false)} aria-describedby={confirming.text ? 'sdui-confirm' : undefined}>
          <DialogTitle>{confirming.title}</DialogTitle>
          {confirming.text && <DialogContent><DialogContentText id="sdui-confirm">{confirming.text}</DialogContentText></DialogContent>}
          <DialogActions>
            <Button onClick={() => answer(confirming, false)}>Cancel</Button>
            <Button variant="contained" onClick={() => answer(confirming, true)}>{confirming.label}</Button>
          </DialogActions>
        </Dialog>
      )}
    </SduiContext.Provider>
  );
}

/** The same-origin fetcher of a portal: JSON, `x-portal-request` on writes, the session cookie. */
export const browserFetcher: Fetcher = async (method, url, body) => {
  const headers: Record<string, string> = { accept: 'application/json' };
  if (method !== 'GET') headers['x-portal-request'] = '1';
  if (body !== undefined) headers['content-type'] = 'application/json';
  const res = await fetch(url, { method, headers, credentials: 'same-origin', body: body === undefined ? undefined : JSON.stringify(body) });
  const text = res.status === 204 ? '' : await res.text();
  let data: Json = null;
  try { data = text ? (JSON.parse(text) as Json) : null; } catch { data = null; }
  if (res.status === 401 && isObject(data) && typeof data.login === 'string') {
    const login = new URL(data.login);
    login.searchParams.set('return', window.location.href);
    window.location.assign(login.toString());
  }
  return { ok: res.ok, status: res.status, data };
};
