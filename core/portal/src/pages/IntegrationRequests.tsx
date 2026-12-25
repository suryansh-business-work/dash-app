import Add from '@mui/icons-material/Add';
import OpenInNew from '@mui/icons-material/OpenInNew';
import { Alert, Button, Card, Chip, Link, MenuItem, Skeleton, Stack, Table, TableBody, TableCell, TableContainer, TableHead, TableRow, TextField, ToggleButton, ToggleButtonGroup, Typography } from '@mui/material';
import { useState, type FormEvent } from 'react';
import { GROUPS } from '../../server/catalog/index.ts';
import type { RequestStatus, RequestView } from '../../server/platform/requests.ts';
import { api, ApiError, useApi } from '../api.ts';
import { Page } from '../components/Page.tsx';
import { REQUESTS_CHANGED_EVENT } from '../components/Sidebar.tsx';
import { formatDate, formatDateTime } from '../dates.tsx';
import { FormDrawer } from '../components/FormDrawer.tsx';

const STATUSES: Array<{ value: RequestStatus; label: string; color: 'warning' | 'info' | 'primary' | 'success' | 'default' }> = [
  { value: 'requested', label: 'Requested', color: 'warning' },
  { value: 'planned', label: 'Planned', color: 'info' },
  { value: 'in-progress', label: 'In progress', color: 'primary' },
  { value: 'added', label: 'Added', color: 'success' },
  { value: 'declined', label: 'Declined', color: 'default' },
];
const statusOf = (value: RequestStatus) => STATUSES.find((status) => status.value === value) ?? { value, label: value, color: 'default' as const };
const groupName = (id: string) => GROUPS.find((group) => group.id === id)?.name ?? (id ? 'Other' : '—');
const changed = () => window.dispatchEvent(new Event(REQUESTS_CHANGED_EVENT));

/** Answer a request: its status and a note the organization sees. */
function AnswerDialog({ request, onClose, onSaved }: Readonly<{ request: RequestView; onClose: () => void; onSaved: (request: RequestView) => void }>) {
  const [status, setStatus] = useState<RequestStatus>(request.status);
  const [response, setResponse] = useState(request.response);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      onSaved(await api<RequestView>(`/platform/integration-requests/${encodeURIComponent(request.id)}`, { method: 'PUT', body: { status, response } }));
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not save');
      setBusy(false);
    }
  };

  return (
    <FormDrawer
      title={request.title} onClose={onClose} onSubmit={(event) => void submit(event)} busy={busy} validate changed={status !== request.status || response !== request.response}
      actions={<Button type="submit" variant="contained" disabled={busy}>{busy ? 'Saving…' : request.orgId ? 'Save and notify' : 'Save'}</Button>}
    >
      <Stack spacing={2.5}>
        <Typography variant="body2" color="text.secondary">
          {request.orgName} · {groupName(request.group)} · asked by {request.requestedBy || 'unknown'} on {formatDateTime(request.createdAt)}
        </Typography>
        {request.website && <Link href={request.website} target="_blank" rel="noopener noreferrer" sx={{ display: 'flex', alignItems: 'center', gap: 0.5, fontSize: 14 }}>{request.website} <OpenInNew sx={{ fontSize: 14 }} /></Link>}
        {request.details && <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap' }}>{request.details}</Typography>}
        <TextField select label="Status" value={status} onChange={(event) => setStatus(event.target.value as RequestStatus)}>
          {STATUSES.map((item) => <MenuItem key={item.value} value={item.value}>{item.label}</MenuItem>)}
        </TextField>
        <TextField label="Response" value={response} onChange={(event) => setResponse(event.target.value)} multiline minRows={3}
          helperText={request.orgId ? 'Shown to the organization in its Integrations portal.' : 'A note for super-admins.'} slotProps={{ htmlInput: { maxLength: 5000 } }} />
        {error && <Alert severity="error">{error}</Alert>}
      </Stack>
    </FormDrawer>
  );
}

/** Notes down a request directly (for example one made by phone). */
function AddDialog({ onClose, onAdded }: Readonly<{ onClose: () => void; onAdded: (request: RequestView) => void }>) {
  const [title, setTitle] = useState('');
  const [group, setGroup] = useState<string>(GROUPS[0]?.id ?? 'other');
  const [website, setWebsite] = useState('');
  const [details, setDetails] = useState('');
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setErrors({});
    setError(null);
    try {
      onAdded(await api<RequestView>('/platform/integration-requests', { method: 'POST', body: { title, group, website: website.trim(), details } }));
    } catch (err) {
      if (err instanceof ApiError && Object.keys(err.fields).length) setErrors(err.fields);
      else setError(err instanceof Error ? err.message : 'Could not add the request');
      setBusy(false);
    }
  };

  return (
    <FormDrawer
      title="Add request" onClose={onClose} onSubmit={(event) => void submit(event)} busy={busy} validate
      actions={<Button type="submit" variant="contained" disabled={busy}>{busy ? 'Adding…' : 'Add request'}</Button>}
    >
      <Stack spacing={2.5}>
        <TextField label="Integration" value={title} onChange={(event) => setTitle(event.target.value)} required autoFocus placeholder="For example Zoho Mail"
          error={!!errors.title} helperText={errors.title ?? ' '} slotProps={{ htmlInput: { maxLength: 200 } }} />
        <TextField select label="Group" value={group} onChange={(event) => setGroup(event.target.value)} error={!!errors.group} helperText={errors.group ?? ' '}>
          {GROUPS.map((item) => <MenuItem key={item.id} value={item.id}>{item.name}</MenuItem>)}
          <MenuItem value="other">Other</MenuItem>
        </TextField>
        <TextField label="Website" value={website} onChange={(event) => setWebsite(event.target.value)} placeholder="https://"
          error={!!errors.website} helperText={errors.website ?? 'Optional: the provider’s site or API docs.'} />
        <TextField label="Details" value={details} onChange={(event) => setDetails(event.target.value)} multiline minRows={3}
          error={!!errors.details} helperText={errors.details ?? 'Optional: what it is needed for.'} slotProps={{ htmlInput: { maxLength: 5000 } }} />
        {error && <Alert severity="error">{error}</Alert>}
      </Stack>
    </FormDrawer>
  );
}

/** Integration requests from every organization, newest first, answered with a status and a note. */
export function IntegrationRequestsPage() {
  const { data, error, reload, setData } = useApi<RequestView[]>('/platform/integration-requests');
  const [filter, setFilter] = useState<RequestStatus | 'all'>('all');
  const [answering, setAnswering] = useState<RequestView | null>(null);
  const [adding, setAdding] = useState(false);

  if (error) return <Alert severity="error" action={<Button onClick={() => void reload()}>Retry</Button>}>{error}</Alert>;
  if (!data) return <Skeleton variant="rounded" height={420} />;

  const count = (status: RequestStatus) => data.filter((item) => item.status === status).length;
  const rows = filter === 'all' ? data : data.filter((item) => item.status === filter);
  const saved = (request: RequestView) => {
    setData((current) => current?.map((item) => (item.id === request.id ? request : item)) ?? current);
    setAnswering(null);
    changed();
  };
  const added = (request: RequestView) => {
    setData((current) => [request, ...(current ?? [])]);
    setAdding(false);
    changed();
  };

  return (
    <Page
      title="Integration requests" description="Providers organizations asked for in their Integrations portal. Set a status and a response; the organization sees both."
      actions={<Button variant="contained" startIcon={<Add />} onClick={() => setAdding(true)}>Add request</Button>}
    >
      <ToggleButtonGroup exclusive size="small" value={filter} onChange={(_, value: RequestStatus | 'all' | null) => value && setFilter(value)} aria-label="Filter by status" sx={{ flexWrap: 'wrap' }}>
        <ToggleButton value="all">All ({data.length})</ToggleButton>
        {STATUSES.map((status) => <ToggleButton key={status.value} value={status.value}>{status.label} ({count(status.value)})</ToggleButton>)}
      </ToggleButtonGroup>
      {rows.length === 0 ? (
        <Typography color="text.secondary">{data.length === 0 ? 'No requests yet. Organizations ask for integrations from their Integrations portal.' : 'No requests with this status.'}</Typography>
      ) : (
        <Card variant="outlined">
          <TableContainer>
            <Table aria-label="Integration requests">
              <TableHead>
                <TableRow>
                  <TableCell>Organization</TableCell>
                  <TableCell>Integration</TableCell>
                  <TableCell>Group</TableCell>
                  <TableCell>Requested by</TableCell>
                  <TableCell>Date</TableCell>
                  <TableCell>Status</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {rows.map((item) => (
                  <TableRow key={item.id} hover onClick={() => setAnswering(item)} sx={{ cursor: 'pointer' }}>
                    <TableCell>{item.orgName}</TableCell>
                    <TableCell>
                      <Button variant="text" size="small" onClick={(event) => { event.stopPropagation(); setAnswering(item); }} sx={{ p: 0, minWidth: 0, fontWeight: 700, textAlign: 'left', justifyContent: 'flex-start' }}
                        aria-label={`Answer the request for ${item.title}`}>
                        {item.title}
                      </Button>
                      {item.response && <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }} noWrap>{item.response}</Typography>}
                    </TableCell>
                    <TableCell>{groupName(item.group)}</TableCell>
                    <TableCell sx={{ fontSize: 14 }}>{item.requestedBy}</TableCell>
                    <TableCell sx={{ whiteSpace: 'nowrap' }}>{formatDate(item.createdAt)}</TableCell>
                    <TableCell><Chip size="small" color={statusOf(item.status).color} label={statusOf(item.status).label} /></TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </TableContainer>
        </Card>
      )}
      {answering && <AnswerDialog request={answering} onClose={() => setAnswering(null)} onSaved={saved} />}
      {adding && <AddDialog onClose={() => setAdding(false)} onAdded={added} />}
    </Page>
  );
}
