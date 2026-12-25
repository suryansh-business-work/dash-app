/**
 * API docs, read from the list the server routes by: every call with its scope, parameters, a curl to copy, a sample
 * answer, a live Try it and a test that needs no key; the events, the fields of every module, and the errors.
 */
import { Card, CodeBlock, Empty, errorMessage, ScrollBox, SectionHeader, UrlTabs, usePortal } from '@dashapp/platform-ui';
import ExpandMore from '@mui/icons-material/ExpandMore';
import PlayArrow from '@mui/icons-material/PlayArrow';
import Accordion from '@mui/material/Accordion';
import AccordionDetails from '@mui/material/AccordionDetails';
import AccordionSummary from '@mui/material/AccordionSummary';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Divider from '@mui/material/Divider';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { testEndpoint, type Catalogue, type EndpointTest } from './api.ts';
import { buildBody, buildCurl, buildPath, KEY_HEADER, type ApiEndpoint } from './apiReference.ts';
import { useManager, WithCatalogue } from './common.tsx';

const METHOD_COLOR: Record<ApiEndpoint['method'], 'success' | 'primary' | 'warning' | 'error'> = { GET: 'success', POST: 'primary', PUT: 'warning', DELETE: 'error' };
const AUTH_LABEL: Record<ApiEndpoint['auth'], string> = { session: 'Signed in', key: 'API key', mcp: 'MCP token', none: 'Open' };

export function ApiDocs({ title }: Readonly<{ title: string }>) {
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Call the organization from your own apps: with a key from outside, or signed in on any portal. Try any call from here." />
      <WithCatalogue>
        {(c) => (
          <UrlTabs
            label="API docs"
            items={[
              { value: 'calls', label: 'Calls', content: <Calls catalogue={c} /> },
              { value: 'events', label: 'Events', content: <Events catalogue={c} /> },
              { value: 'model', label: 'Modules and fields', content: <Model catalogue={c} /> },
              { value: 'errors', label: 'Errors and limits', content: <Errors catalogue={c} /> },
            ]}
          />
        )}
      </WithCatalogue>
    </Stack>
  );
}

const Say = ({ children }: Readonly<{ children: ReactNode }>) => <Typography variant="body2">{children}</Typography>;

function Calls({ catalogue }: Readonly<{ catalogue: Catalogue }>) {
  const [apiKey, setApiKey] = useState('');
  const [find, setFind] = useState('');
  const wanted = find.trim().toLowerCase();
  const found = catalogue.endpoints.filter((e) => `${e.method} ${e.path} ${e.title}`.toLowerCase().includes(wanted));
  const groups = [...new Set(found.map((e) => e.group))];
  return (
    <Stack spacing={2}>
      <Card title="Getting started">
        <Stack spacing={1}>
          <Say><b>With a key.</b> Calls to <code>{`${catalogue.origin}${catalogue.base}`}</code> send an API key in the <code>{catalogue.header}</code> header (or <code>Authorization: Bearer</code>). What a key may do is in its scopes.</Say>
          <Say><b>Signed in.</b> The calls of a portal carry the sign-in cookie instead, and answer on the address of each portal. Writes need the header <code>x-portal-request: 1</code>.</Say>
          <Say><b>Correlation id.</b> Every answer has an <code>x-correlation-id</code> header. Search the request logs for it to find the call.</Say>
          <Stack spacing={0.5}>
            {[...catalogue.scopes, ...catalogue.recordScopes].map((s) => (
              <Stack key={s.id} direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}><Chip size="small" label={s.id} /><Say>{s.about}</Say></Stack>
            ))}
          </Stack>
        </Stack>
      </Card>
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={2}>
        <TextField size="small" fullWidth label="Find a call" value={find} onChange={(e) => setFind(e.target.value)} helperText="By method, address or name." />
        <TextField size="small" fullWidth type="password" autoComplete="off" label="API key" placeholder="dk_live_…" value={apiKey} onChange={(e) => setApiKey(e.target.value)} helperText="Used by the examples and Try it. Never stored." />
      </Stack>
      {groups.length === 0 && <Empty>No call fits your search.</Empty>}
      {groups.map((group) => (
        <Stack key={group} spacing={1}>
          <Typography variant="h2" component="h2">{group}</Typography>
          {found.filter((e) => e.group === group).map((e) => <Endpoint key={e.id} endpoint={e} apiKey={apiKey} origin={catalogue.origin} />)}
        </Stack>
      ))}
    </Stack>
  );
}

function Endpoint({ endpoint, apiKey, origin }: Readonly<{ endpoint: ApiEndpoint; apiKey: string; origin: string }>) {
  const { org } = usePortal();
  const manager = useManager();
  const [values, setValues] = useState<Record<string, string>>(() =>
    Object.fromEntries(endpoint.params.map((p) => [p.name, p.name === 'org' ? org.slug : (p.example ?? '')])),
  );
  return (
    <Accordion disableGutters variant="outlined" slotProps={{ transition: { unmountOnExit: true } }}>
      <AccordionSummary expandIcon={<ExpandMore />}>
        <Stack direction="row" spacing={1.25} sx={{ alignItems: 'center', minWidth: 0, flexWrap: 'wrap' }}>
          <Chip size="small" color={METHOD_COLOR[endpoint.method]} label={endpoint.method} sx={{ fontWeight: 700 }} />
          <Typography sx={{ fontFamily: 'monospace', fontSize: 13 }}>{endpoint.path}</Typography>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{endpoint.title}</Typography>
          <Chip size="small" variant="outlined" label={AUTH_LABEL[endpoint.auth]} />
          {endpoint.scope && <Chip size="small" variant="outlined" label={`Scope: ${endpoint.scope}`} />}
        </Stack>
      </AccordionSummary>
      <AccordionDetails>
        <Stack spacing={1.5}>
          <Typography variant="body2" color="text.secondary">{endpoint.description}</Typography>
          {endpoint.params.length > 0 && (
            <Box component="ul" sx={{ m: 0, pl: 2.5 }}>
              {endpoint.params.map((p) => (
                <Typography key={p.name} component="li" variant="body2">
                  <code>{p.name}</code> ({p.where}{p.required ? ', required' : ''}): {p.description}
                </Typography>
              ))}
            </Box>
          )}
          <CodeBlock label="Example" text={buildCurl(endpoint, values, origin, apiKey)} />
          <CodeBlock label="Sample response" text={endpoint.sampleResponse} />
          {endpoint.tryable && (
            <>
              <Divider />
              <TryIt endpoint={endpoint} apiKey={apiKey} values={values} onValues={setValues} canTest={manager && endpoint.safe} />
            </>
          )}
        </Stack>
      </AccordionDetails>
    </Accordion>
  );
}

type TryProps = Readonly<{ endpoint: ApiEndpoint; apiKey: string; values: Record<string, string>; onValues: (v: Record<string, string>) => void; canTest?: boolean }>;
type Reply = { status: number; text: string; note?: string };

/** What a server-side test found, as one line under its status. */
const testNote = (t: EndpointTest) => `${t.ms} ms, correlation id ${t.correlationId}${t.error ? `. ${t.error}` : ''}`;

/** Fill in the parameters and send the real request, or let the server run it without a key; the answer shows with its status. */
export function TryIt({ endpoint, apiKey, values, onValues, canTest = false }: TryProps) {
  const { org } = usePortal();
  const [busy, setBusy] = useState(false);
  const [reply, setReply] = useState<Reply | null>(null);
  const [error, setError] = useState<string | null>(null);
  const missing = endpoint.params.some((p) => p.required && !values[p.name]?.trim());
  const needsKey = endpoint.auth === 'key' && !apiKey.trim();

  const run = async (how: () => Promise<Reply>) => {
    setError(null);
    setReply(null);
    setBusy(true);
    try {
      setReply(await how());
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const send = async (): Promise<Reply> => {
    const body = buildBody(endpoint, values);
    const headers: Record<string, string> = { accept: 'application/json' };
    if (endpoint.auth === 'key') headers[KEY_HEADER] = apiKey.trim();
    if (endpoint.method !== 'GET') headers['x-portal-request'] = '1';
    if (body) headers['content-type'] = 'application/json';
    const res = await fetch(buildPath(endpoint, values), { method: endpoint.method, headers, credentials: 'same-origin', body: body ? JSON.stringify(body) : undefined });
    return { status: res.status, text: res.status === 204 ? '' : await res.text() };
  };
  const test = async (): Promise<Reply> => {
    const t = await testEndpoint(org.slug, endpoint.id, values);
    return { status: t.status, text: t.response ?? '', note: testNote(t) };
  };

  return (
    <Stack spacing={1.25}>
      <Typography variant="caption" color="text.secondary" sx={{ fontWeight: 700 }}>Try it</Typography>
      {endpoint.params.map((p) => (
        <TextField
          key={p.name} size="small" fullWidth required={p.required} label={`${p.name} (${p.where})`} value={values[p.name] ?? ''}
          multiline={p.where === 'body'} minRows={p.where === 'body' ? 2 : undefined}
          onChange={(e) => onValues({ ...values, [p.name]: e.target.value })}
        />
      ))}
      <Stack direction="row" spacing={1}>
        <Button variant="contained" color="inherit" startIcon={<PlayArrow />} onClick={() => void run(send)} disabled={busy || missing || needsKey}>
          {busy ? 'Sending…' : 'Send request'}
        </Button>
        {canTest && <Button variant="outlined" color="inherit" onClick={() => void run(test)} disabled={busy || missing}>Test without a key</Button>}
      </Stack>
      {needsKey && <Typography variant="caption" color="text.secondary">Enter an API key above to send this call.</Typography>}
      {endpoint.method !== 'GET' && <Typography variant="caption" color="text.secondary">This changes real data in this organization.</Typography>}
      {error && <Alert severity="error">{error}</Alert>}
      {reply && (
        <Box>
          <Typography variant="caption" sx={{ fontWeight: 700, color: reply.status < 400 ? 'success.main' : 'error.main' }}>Status {reply.status}</Typography>
          {reply.note && <Typography variant="caption" color="text.secondary" component="div">{reply.note}</Typography>}
          {reply.text && <CodeBlock label="Response" text={reply.text} />}
        </Box>
      )}
    </Stack>
  );
}

// ---- Events, fields, errors ----

const NOT_YET = 'The portals have not told what they are made of yet. Try again in a minute.';

/** A menu of the portals, and the modules of the chosen one. */
function ByPortal<M extends { id: string; name: string }>({ portals, children }: Readonly<{ portals: Array<{ id: string; name: string; modules: M[] }>; children: (module: M) => ReactNode }>) {
  const [portal, setPortal] = useState(portals[0]?.id);
  const open = portals.find((p) => p.id === portal);
  if (!open) return <Empty>{NOT_YET}</Empty>;
  return (
    <Stack spacing={2}>
      <TextField select size="small" label="Portal" value={open.id} onChange={(e) => setPortal(e.target.value)} sx={{ maxWidth: 320 }}>
        {portals.map((p) => <MenuItem key={p.id} value={p.id}>{p.name}</MenuItem>)}
      </TextField>
      {open.modules.map((m) => <Card key={m.id} title={m.name}>{children(m)}</Card>)}
    </Stack>
  );
}

function Lines({ label, head, rows }: Readonly<{ label: string; head: string[]; rows: string[][] }>) {
  return (
    <ScrollBox label={label}>
      <Table size="small" aria-label={label}>
        <TableHead><TableRow>{head.map((h) => <TableCell key={h}>{h}</TableCell>)}</TableRow></TableHead>
        <TableBody>{rows.map((r) => <TableRow key={r[0]}>{r.map((v, i) => <TableCell key={head[i]} sx={i === 0 ? { fontFamily: 'monospace' } : undefined}>{v}</TableCell>)}</TableRow>)}</TableBody>
      </Table>
    </ScrollBox>
  );
}

function Events({ catalogue }: Readonly<{ catalogue: Catalogue }>) {
  return (
    <Stack spacing={2}>
      <Say>Every change in a portal is an event. Webhooks get them as they happen; the feed (<code>{`GET ${catalogue.base}/events`}</code>) keeps them for 7 days.</Say>
      <ByPortal portals={catalogue.events}>
        {(m) => <Lines label={`Events of ${m.name}`} head={['Event', 'When']} rows={[...m.events.map((e) => [e.type, e.label]), [m.all, 'All of these']]} />}
      </ByPortal>
    </Stack>
  );
}

function Model({ catalogue }: Readonly<{ catalogue: Catalogue }>) {
  return (
    <Stack spacing={2}>
      <Say>What is in the <code>values</code> of an event or a record, by portal and module. Private fields are never sent, so they are not listed.</Say>
      <ByPortal portals={catalogue.model}>
        {(m) => <Lines label={`Fields of ${m.name}`} head={['Field', 'Name', 'Type', 'Values']} rows={m.fields.map((f) => [f.key, f.label, f.type, (f.options ?? []).join(', ')])} />}
      </ByPortal>
    </Stack>
  );
}

function Errors({ catalogue }: Readonly<{ catalogue: Catalogue }>) {
  return (
    <Stack spacing={2}>
      <Card title="What an error looks like">
        <Stack spacing={1}>
          <Say>Every error has a message for people, a <code>code</code> for your app and the <code>correlationId</code> of the call. A 422 names the wrong fields.</Say>
          <CodeBlock label="An error" text={'{ "error": "Check the highlighted fields.", "code": "invalid", "correlationId": "q8Zr…", "fields": { "url": "Use an https address." } }'} />
        </Stack>
      </Card>
      <Lines label="Errors" head={['Code', 'Status', 'What it means']} rows={catalogue.errors.map((e) => [e.code, String(e.status), e.about])} />
      <Card title="Limits">
        <Stack spacing={1}>
          <Say>A client has its own number of requests per minute, counted over all its keys. A key without a client gets 60. Over the limit the answer is 429, and <code>retry-after</code> says how many seconds to wait.</Say>
        </Stack>
      </Card>
    </Stack>
  );
}
