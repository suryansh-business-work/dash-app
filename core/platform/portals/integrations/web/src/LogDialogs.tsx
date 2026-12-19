import { errorMessage, formatDateTime, formatMoney, useApi } from '@dashapp/platform-ui';
import CancelIcon from '@mui/icons-material/Cancel';
import CheckCircleIcon from '@mui/icons-material/CheckCircle';
import InfoOutlinedIcon from '@mui/icons-material/InfoOutlined';
import WarningAmberIcon from '@mui/icons-material/WarningAmber';
import { Alert, Box, Button, Chip, CircularProgress, Dialog, DialogActions, DialogContent, DialogTitle, FormControlLabel, MenuItem, Stack, Switch, TextField, Typography } from '@mui/material';
import { Fragment, useState, type ReactNode } from 'react';
import { callRecordPath, callRecordsPath, callsPath, diagnosticsPath, replayWebhook, webhooksPath } from './api.ts';
import type { CallEntry, CallRecord, Check, Connection, WebhookEntry, WebhookResult } from './types.ts';

type Props = Readonly<{ org: string; connection: Connection; onClose: () => void }>;

const time = (ms: number) => formatDateTime(new Date(ms).toISOString());

/** A dialog that lists something about one connection: its error, its loading, its emptiness and its rows. */
export function ListDialog({
  title,
  note,
  error,
  loading,
  empty,
  actions,
  onClose,
  children,
}: Readonly<{ title: string; note?: string; error: Error | null; loading: boolean; empty: string | null; actions?: ReactNode; onClose: () => void; children: ReactNode }>) {
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm">
      <DialogTitle>{title}</DialogTitle>
      <DialogContent>
        {note && (
          <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>
            {note}
          </Typography>
        )}
        {error && <Alert severity="error">{errorMessage(error)}</Alert>}
        {loading && (
          <Box sx={{ display: 'grid', placeItems: 'center', py: 3 }}>
            <CircularProgress size={22} aria-label="Loading" />
          </Box>
        )}
        {empty && <Typography variant="body2">{empty}</Typography>}
        {children}
      </DialogContent>
      <DialogActions>
        {actions}
        <Button onClick={onClose} variant="contained">
          Close
        </Button>
      </DialogActions>
    </Dialog>
  );
}

export const Rows = ({ children }: Readonly<{ children: ReactNode }>) => (
  <Stack component="ul" divider={<Box component="li" aria-hidden sx={{ borderTop: 1, borderColor: 'divider', listStyle: 'none' }} />} sx={{ m: 0, p: 0, listStyle: 'none' }}>
    {children}
  </Stack>
);

const WHAT: Record<WebhookEntry['items'][number]['what'], string> = { report: 'Report', message: 'Message', payment: 'Payment news', comment: 'Comment', mention: 'Mention', account: 'Account' };

const STATE_ICON: Record<Check['state'], ReactNode> = {
  ok: <CheckCircleIcon color="success" fontSize="small" titleAccess="Good" />,
  warn: <WarningAmberIcon color="warning" fontSize="small" titleAccess="Look at this" />,
  bad: <CancelIcon color="error" fontSize="small" titleAccess="Wrong" />,
  info: <InfoOutlinedIcon color="disabled" fontSize="small" titleAccess="Note" />,
};

/** Checks as a list: how each stands, what it is and the details. */
export const Checks = ({ checks }: Readonly<{ checks: Check[] }>) => (
  <Rows>
    {checks.map((c) => (
      <Stack component="li" key={c.id} direction="row" sx={{ gap: 1, py: 0.75 }}>
        {STATE_ICON[c.state]}
        <Box sx={{ minWidth: 0 }}>
          <Typography variant="subtitle2">{c.label}</Typography>
          {(c.detail || c.at) && (
            <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
              {[c.detail, c.at && formatDateTime(c.at)].filter(Boolean).join(' · ')}
            </Typography>
          )}
        </Box>
      </Stack>
    ))}
  </Rows>
);

/** Everything that can be wrong with one connection, in one list. It does not call the provider. */
export function DiagnosticsDialog({ org, connection, onClose }: Props) {
  const { data, error, loading, reload } = useApi<{ checks: Check[] }>(diagnosticsPath(org, connection.id));
  return (
    <ListDialog
      title={`Diagnostics · ${connection.name}`}
      error={error}
      loading={loading}
      empty={null}
      onClose={onClose}
      actions={
        <Button onClick={reload} disabled={loading}>
          Check again
        </Button>
      }
    >
      <Checks checks={data?.checks ?? []} />
    </ListDialog>
  );
}

const RESULT: Record<WebhookResult, { label: string; color: 'success' | 'warning' | 'error' | 'default' }> = {
  handled: { label: 'Taken', color: 'success' },
  unknown: { label: 'No such message', color: 'warning' },
  ignored: { label: 'Nothing for us', color: 'default' },
  off: { label: 'Switched off', color: 'warning' },
  failed: { label: 'Not handled', color: 'error' },
  refused: { label: 'Wrong signature', color: 'error' },
  unreadable: { label: 'Unreadable', color: 'error' },
};

const SIGNATURE: Record<WebhookEntry['signature'], string> = { ok: 'signature checked', unchecked: 'signature not checked', bad: 'wrong signature' };

/** What the provider posted to the connection's address, and what became of it. A kept post can be read again. */
export function WebhookLogDialog({ org, connection, onClose }: Props) {
  const [result, setResult] = useState<WebhookResult | ''>('');
  const [busy, setBusy] = useState<string | null>(null);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const { data, error, loading, reload } = useApi<{ webhooks: WebhookEntry[] }>(webhooksPath(org, connection.id, result));
  const rows = data?.webhooks ?? [];

  async function replay(id: string) {
    setBusy(id);
    try {
      const row = await replayWebhook(org, id);
      const fine = row.result === 'handled';
      setSaid({ ok: fine, text: `Read again: ${RESULT[row.result].label.toLowerCase()}.` });
      reload();
    } catch (err) {
      setSaid({ ok: false, text: errorMessage(err) });
    } finally {
      setBusy(null);
    }
  }

  return (
    <ListDialog
      title={`Webhook log · ${connection.name}`}
      note="Posts of the last 14 days. What they said is kept sealed for 72 hours, only to read it again; phone numbers and addresses are shortened."
      error={error}
      loading={loading && !data}
      empty={data && rows.length === 0 ? (result ? 'No such posts.' : 'The provider has posted nothing yet.') : null}
      onClose={onClose}
      actions={
        <Button onClick={reload} disabled={loading}>
          Refresh
        </Button>
      }
    >
      <TextField select size="small" label="Show" value={result} onChange={(e) => setResult(e.target.value as WebhookResult | '')} sx={{ minWidth: 200, mt: 0.5, mb: 1 }}>
        <MenuItem value="">Everything</MenuItem>
        {Object.entries(RESULT).map(([id, r]) => (
          <MenuItem key={id} value={id}>
            {r.label}
          </MenuItem>
        ))}
      </TextField>
      {said && (
        <Alert severity={said.ok ? 'success' : 'warning'} onClose={() => setSaid(null)} sx={{ mb: 1 }}>
          {said.text}
        </Alert>
      )}
      <Rows>
        {rows.map((w) => (
          <Box component="li" key={w.id} sx={{ py: 0.75 }}>
            <Stack direction="row" sx={{ alignItems: 'center', gap: 1, flexWrap: 'wrap' }}>
              <Chip size="small" label={RESULT[w.result].label} color={RESULT[w.result].color} variant="outlined" sx={{ height: 20 }} />
              <Typography variant="caption" color="text.secondary" sx={{ flexGrow: 1 }}>
                {time(w.at)} · {SIGNATURE[w.signature]}
                {w.times > 1 && ` · posted ${w.times} times`}
                {w.replays > 0 && ` · read again ${w.replays} times`}
              </Typography>
              {w.replayable && (
                <Button size="small" onClick={() => void replay(w.id)} disabled={busy !== null}>
                  Read again
                </Button>
              )}
            </Stack>
            {w.error && (
              <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>
                {w.error}
              </Typography>
            )}
            {w.items.map((item) => (
              <Typography key={`${item.what}-${item.reference}-${item.state}`} variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>
                {WHAT[item.what]}: {[item.state, item.who, item.reference].filter(Boolean).join(' · ')}
              </Typography>
            ))}
          </Box>
        ))}
      </Rows>
    </ListDialog>
  );
}

/** The requests made to the provider: what for, how it answered and how long it took. */
export function CallsDialog({ org, connection, onClose }: Props) {
  const [failed, setFailed] = useState(false);
  const { data, error, loading, reload } = useApi<{ calls: CallEntry[] }>(callsPath(org, connection.id, failed));
  const rows = data?.calls ?? [];
  return (
    <ListDialog
      title={`Provider calls · ${connection.name}`}
      note="Requests to the provider in the last 14 days, without keys, numbers or what was sent."
      error={error}
      loading={loading && !data}
      empty={data && rows.length === 0 ? (failed ? 'No failed calls.' : 'Nothing was asked of the provider yet.') : null}
      onClose={onClose}
      actions={
        <Button onClick={reload} disabled={loading}>
          Refresh
        </Button>
      }
    >
      <FormControlLabel control={<Switch size="small" checked={failed} onChange={(e) => setFailed(e.target.checked)} />} label={<Typography variant="body2">Only failed</Typography>} />
      <Rows>
        {rows.map((c) => (
          <Box component="li" key={c.id} sx={{ py: 0.75 }}>
            <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
              <Chip size="small" label={c.status ?? 'No answer'} color={c.ok ? 'success' : 'error'} variant="outlined" sx={{ height: 20 }} />
              <Typography variant="caption" color="text.secondary">
                {time(c.at)} · {c.millis} ms · {c.purpose}
              </Typography>
            </Stack>
            <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}>
              {c.method} {c.host}
              {c.path}
            </Typography>
            {c.error && (
              <Typography variant="body2" color="error" sx={{ overflowWrap: 'anywhere' }}>
                {c.error}
              </Typography>
            )}
          </Box>
        ))}
      </Rows>
    </ListDialog>
  );
}

/** "1:05" for 65 seconds. */
const length = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.round(seconds % 60)).padStart(2, '0')}`;

/** Everything the carrier keeps about one call. */
function CallFacts({ org, id, call }: Readonly<{ org: string; id: string; call: string }>) {
  const { data, error } = useApi<{ facts: { label: string; value: string }[] }>(callRecordPath(org, id, call));
  if (error) return <Alert severity="error">{errorMessage(error)}</Alert>;
  if (!data) return <CircularProgress size={18} aria-label="Loading the call" />;
  return (
    <Box component="dl" sx={{ m: 0, py: 0.5, display: 'grid', gridTemplateColumns: 'minmax(90px, 1fr) 2fr', columnGap: 1.5, rowGap: 0.25, typography: 'body2' }}>
      {data.facts.map((f) => (
        <Fragment key={f.label}>
          <Box component="dt" sx={{ color: 'text.secondary' }}>
            {f.label}
          </Box>
          <Box component="dd" sx={{ m: 0, overflowWrap: 'anywhere' }}>
            {f.value}
          </Box>
        </Fragment>
      ))}
    </Box>
  );
}

/** The calls as the carrier has them, with their length and cost, page by page. */
export function CallRecordsDialog({ org, connection, onClose }: Props) {
  const [number, setNumber] = useState('');
  const [from, setFrom] = useState('');
  const [asked, setAsked] = useState({ page: 0, number: '', from: '' });
  const [open, setOpen] = useState<string | null>(null);
  const { data, error, loading } = useApi<{ records: CallRecord[]; page: number; more: boolean }>(callRecordsPath(org, connection.id, asked.page, asked.number, asked.from));
  const rows = data?.records ?? [];
  const go = (page: number) => setAsked((a) => ({ ...a, page }));
  return (
    <ListDialog
      title={`Call records · ${connection.name}`}
      error={error}
      loading={loading}
      empty={!loading && data && rows.length === 0 ? 'The carrier has no calls here.' : null}
      onClose={onClose}
      actions={
        <>
          <Button onClick={() => go(asked.page - 1)} disabled={loading || asked.page === 0}>
            Newer
          </Button>
          <Button onClick={() => go(asked.page + 1)} disabled={loading || !data?.more}>
            Older
          </Button>
        </>
      }
    >
      <Stack
        component="form"
        direction="row"
        onSubmit={(e) => {
          e.preventDefault();
          setAsked({ page: 0, number: number.trim(), from: from.trim() });
        }}
        sx={{ gap: 1, mt: 0.5, mb: 1, flexWrap: 'wrap' }}
      >
        <TextField size="small" label="Calls to" type="tel" value={number} onChange={(e) => setNumber(e.target.value)} placeholder="+91 98765 43210" />
        <TextField size="small" label="Calls from" type="tel" value={from} onChange={(e) => setFrom(e.target.value)} placeholder="+91 98765 43210" />
        <Button type="submit">Find</Button>
      </Stack>
      <Rows>
        {rows.map((r) => (
          <Box component="li" key={r.id} sx={{ py: 0.75 }}>
            <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
              <Typography variant="body2" sx={{ flexGrow: 1 }}>
                {r.from} → {r.to}
              </Typography>
              <Button size="small" aria-expanded={open === r.id} aria-label={`Details of the call to ${r.to}`} onClick={() => setOpen(open === r.id ? null : r.id)}>
                Details
              </Button>
            </Stack>
            <Typography variant="caption" color="text.secondary">
              {[r.at && formatDateTime(r.at), r.direction, r.status, length(r.seconds), r.cost !== null && (r.currency ? formatMoney(r.cost, r.currency) : String(r.cost))].filter(Boolean).join(' · ')}
            </Typography>
            {open === r.id && <CallFacts org={org} id={connection.id} call={r.id} />}
          </Box>
        ))}
      </Rows>
    </ListDialog>
  );
}
