/**
 * Shared connectors: a few tools of one portal that a member lets somebody outside use through their own AI app. The
 * person gets a link to a page of their own that says what it can do, and allows it or not. Owners and admins see all.
 */
import {
  Empty, errorMessage, FormDialog, FormField, FormText, KeyValues, Loading, msg, notifyError, notifySuccess, Problem, rules, ScrollBox, SectionHeader, t, useApi, useConfirm, useDebounced, usePortal, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Checkbox from '@mui/material/Checkbox';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import FormControlLabel from '@mui/material/FormControlLabel';
import FormHelperText from '@mui/material/FormHelperText';
import FormLabel from '@mui/material/FormLabel';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TablePagination from '@mui/material/TablePagination';
import TableRow from '@mui/material/TableRow';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { api, makeShare, portalName, stopShare, type ConnectInfo, type Share, type SharePage, type Tool, type ToolList } from './api.ts';
import { AccessChip, CopyText, KindChip, ShareStatus, when } from './parts.tsx';

const SIZE = 25;
const OPEN: ReadonlyArray<Share['status']> = ['waiting', 'active'];

const SHARE = y.object({
  name: rules.text(60).required(msg('Say what it is for.')).min(2, msg('Say what it is for.')),
  partner: rules.text(120).required(msg('Say who it is for.')).min(2, msg('Say who it is for.')),
  portal: y.string().required(msg('Choose a portal.')),
  tools: y.array(y.string().defined()).defined().min(1, msg('Choose at least one tool.')),
  days: y.number().required(),
});

/** The tools of `portal` that may be shared: the ones that read or change data, never the ones that ask first. */
const shareable = (list: ToolList | null, portal: string): Tool[] => {
  if (!portal) return [];
  const own = list?.portals.find((p) => p.id === portal)?.tools ?? [];
  return [...own, ...(list?.common ?? [])].filter((tool) => tool.kind !== 'confirm');
};

function ToolTicks({ tools, value, onChange, error }: Readonly<{ tools: Tool[]; value: readonly string[]; onChange: (next: string[]) => void; error?: string }>) {
  return (
    <Box component="fieldset" sx={{ border: 0, p: 0, m: 0 }}>
      <FormLabel component="legend">{t('Tools it may use')}</FormLabel>
      <Box sx={{ maxHeight: 260, overflowY: 'auto', mt: 0.5 }}>
        {tools.length === 0 && <Typography variant="body2" color="text.secondary">{t('Choose a portal to see its tools.')}</Typography>}
        {tools.map((tool) => (
          <Stack key={tool.name} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
            <FormControlLabel
              label={tool.name}
              control={<Checkbox size="small" checked={value.includes(tool.name)} onChange={(_, on) => onChange(on ? [...value, tool.name] : value.filter((n) => n !== tool.name))} />}
            />
            <KindChip kind={tool.kind} />
            <Typography variant="caption" color="text.secondary">{tool.description.split('\n')[0]}</Typography>
          </Stack>
        ))}
      </Box>
      {error && <FormHelperText error>{error}</FormHelperText>}
    </Box>
  );
}

function NewShareDialog({ info, list, onClose, onMade }: Readonly<{ info: ConnectInfo; list: ToolList | null; onClose: () => void; onMade: (link: string) => void }>) {
  const { org } = usePortal();
  const usable = info.portals.filter((p) => !p.problem);
  const form = useSchemaForm(SHARE, {
    defaultValues: { name: '', partner: '', portal: usable.length === 1 ? usable[0]!.id : '', tools: [] as string[], days: 30 },
    onSubmit: async (values) => onMade((await makeShare(org.slug, values)).link),
  });
  const portal = form.watch('portal') as string;
  return (
    <FormDialog
      title={t('Share a connector')}
      description={t('Somebody outside {{org}} uses the tools you pick through their own AI app. It works as you, and only for these tools.', { org: org.name })}
      submitLabel={t('Make link')}
      busyLabel={t('Making…')}
      onClose={onClose}
      form={form}
    >
      <FormText name="name" label={t('Name')} required autoFocus hint={t('What it is for, such as “Order status for Acme”.')} />
      <FormText name="partner" label={t('Shared with')} required hint={t('Their name or email. Only you and your admins see this.')} />
      <FormField<string> name="portal">
        {({ value, onChange, error }) => (
          <TextField
            select label={t('Portal')} required value={value} error={Boolean(error)} helperText={error}
            onChange={(e) => { onChange(e.target.value); form.setValue('tools', []); }}
            slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}
          >
            {usable.map((p) => <MenuItem key={p.id} value={p.id}>{p.name}</MenuItem>)}
          </TextField>
        )}
      </FormField>
      <FormField<string[]> name="tools">{({ value, onChange, error }) => <ToolTicks tools={shareable(list, portal)} value={value} onChange={onChange} error={error} />}</FormField>
      <FormField<number> name="days">
        {({ value, onChange }) => (
          <TextField select label={t('Works for')} value={value} onChange={(e) => onChange(Number(e.target.value))} sx={{ maxWidth: 220 }} helperText={t('From the day they allow it.')}>
            {[7, 30, 90].map((d) => <MenuItem key={d} value={d}>{t('{{days}} days', { days: d })}</MenuItem>)}
          </TextField>
        )}
      </FormField>
    </FormDialog>
  );
}

export function Shared({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const info = useApi<ConnectInfo>(api(org.slug, 'connect')).data;
  const tools = useApi<ToolList>(api(org.slug, 'tools')).data ?? null;
  const [q, setQ] = useState('');
  const [status, setStatus] = useState('');
  const [mine, setMine] = useState(false);
  const [page, setPage] = useState(0);
  const [making, setMaking] = useState(false);
  const [link, setLink] = useState('');
  const [open, setOpen] = useState<Share | null>(null);
  const search = useDebounced(q.trim());
  const list = useApi<SharePage>(api(org.slug, 'shares', { q: search, 'f.status': status, mine: mine ? 1 : '', page: page + 1, pageSize: SIZE }));
  const all = list.data?.all ?? false;
  const items = list.data?.items ?? [];
  const closed = !info || info.portals.every((p) => p.problem);
  const filter = (change: () => void) => { change(); setPage(0); };
  const portal = (id: string) => portalName(info?.portals, id);

  const stop = async (s: Share) => {
    const yes = await confirm({
      title: t('Stop “{{name}}”?', { name: s.name }),
      message: t('The link and the connector stop working within seconds. To use it again, share a new one.'),
      confirmLabel: t('Stop it'),
      destructive: true,
    });
    if (!yes) return;
    try {
      await stopShare(org.slug, s.id);
      notifySuccess(t('“{{name}}” was stopped.', { name: s.name }));
      setOpen(null);
    } catch (e) {
      notifyError(errorMessage(e));
    }
    list.reload();
  };

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description={t('Give somebody outside {{org}} a few tools of one portal in their own AI app, without a seat. They see what it can do and allow it first. You can stop it at any time.', { org: org.name })}
        actions={<Button variant="contained" color="inherit" disabled={closed} onClick={() => setMaking(true)}>{t('Share a connector')}</Button>}
      />
      {closed && info && <Alert severity="info">{info.portals[0]?.problem}</Alert>}
      <Stack direction="row" sx={{ gap: 1.5, flexWrap: 'wrap', alignItems: 'center' }}>
        <TextField size="small" label={t('Search')} value={q} onChange={(e) => filter(() => setQ(e.target.value))} placeholder={t('Name or person')} />
        <TextField select size="small" label={t('Status')} value={status} onChange={(e) => filter(() => setStatus(e.target.value))} sx={{ minWidth: 170 }} slotProps={{ select: { displayEmpty: true }, inputLabel: { shrink: true } }}>
          <MenuItem value="">{t('All')}</MenuItem>
          <MenuItem value="waiting">{t('Waiting for an answer')}</MenuItem>
          <MenuItem value="active">{t('Working')}</MenuItem>
          <MenuItem value="declined">{t('Not allowed')}</MenuItem>
          <MenuItem value="expired">{t('Over')}</MenuItem>
          <MenuItem value="revoked">{t('Stopped')}</MenuItem>
        </TextField>
        {all && <FormControlLabel control={<Switch checked={mine} onChange={(_, on) => filter(() => setMine(on))} />} label={t('Only mine')} />}
      </Stack>
      {list.loading && !list.data && <Loading />}
      {list.error && <Problem error={list.error} retry={list.reload} />}
      {list.data && items.length === 0 && <Empty>{search || status ? t('Nothing matches.') : t('Nothing is shared yet.')}</Empty>}
      {items.length > 0 && (
        <Box sx={{ overflowX: 'auto' }}>
          <ScrollBox label={t('Shared connectors')}>
            <Table size="small" aria-label={t('Shared connectors')}>
              <TableHead>
                <TableRow>
                  <TableCell>{t('Name')}</TableCell>
                  <TableCell>{t('Shared with')}</TableCell>
                  {all && <TableCell>{t('Shared by')}</TableCell>}
                  <TableCell>{t('Portal')}</TableCell>
                  <TableCell>{t('May')}</TableCell>
                  <TableCell>{t('Last used')}</TableCell>
                  <TableCell>{t('Works until')}</TableCell>
                  <TableCell>{t('Status')}</TableCell>
                  <TableCell />
                </TableRow>
              </TableHead>
              <TableBody>
                {items.map((s) => (
                  <TableRow key={s.id}>
                    <TableCell sx={{ fontWeight: 600 }}>{s.name}</TableCell>
                    <TableCell>{s.partner}</TableCell>
                    {all && <TableCell>{s.sharedBy}</TableCell>}
                    <TableCell>{portal(s.portal)}</TableCell>
                    <TableCell><AccessChip access={s.access} /></TableCell>
                    <TableCell>{when(s.lastUsedAt)}</TableCell>
                    <TableCell>{s.expiresAt ? when(s.expiresAt) : t('When it is allowed')}</TableCell>
                    <TableCell><ShareStatus status={s.status} /></TableCell>
                    <TableCell sx={{ whiteSpace: 'nowrap', textAlign: 'right' }}>
                      <Button size="small" color="inherit" aria-label={t('Details of {{name}}', { name: s.name })} onClick={() => setOpen(s)}>{t('Details')}</Button>
                      {OPEN.includes(s.status) && <Button size="small" color="error" aria-label={t('Stop {{name}}', { name: s.name })} onClick={() => void stop(s)}>{t('Stop')}</Button>}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </ScrollBox>
          <TablePagination component="div" count={list.data!.total} page={page} rowsPerPage={SIZE} rowsPerPageOptions={[SIZE]} onPageChange={(_, next) => setPage(next)} />
        </Box>
      )}
      {making && info && <NewShareDialog info={info} list={tools} onClose={() => setMaking(false)} onMade={(made) => { setMaking(false); setLink(made); list.reload(); }} />}
      {link && (
        <Dialog open fullWidth maxWidth="sm" aria-labelledby="share-link-title">
          <DialogTitle id="share-link-title">{t('Send this link')}</DialogTitle>
          <DialogContent dividers>
            <Stack spacing={1.5}>
              <Alert severity="warning">{t('Copy it now. It is shown only this once.')}</Alert>
              <CopyText label={t('Link')} text={link} />
              <Typography variant="body2" color="text.secondary">{t('Send it only to the person it is for. They see what the connector can do and who shared it, then allow it or not. The link works once and for 7 days.')}</Typography>
            </Stack>
          </DialogContent>
          <DialogActions><Button variant="contained" color="inherit" onClick={() => setLink('')}>{t('I have copied it')}</Button></DialogActions>
        </Dialog>
      )}
      {open && (
        <Dialog open onClose={() => setOpen(null)} fullWidth maxWidth="sm" aria-labelledby="share-title">
          <DialogTitle id="share-title">{open.name}</DialogTitle>
          <DialogContent dividers>
            <KeyValues items={[
              [t('Shared with'), open.partner],
              [t('Shared by'), open.sharedBy],
              [t('Portal'), portal(open.portal)],
              [t('Tools'), open.tools.join(', ')],
              [t('May'), <AccessChip key="may" access={open.access} />],
              [t('Works for'), t('{{days}} days', { days: open.days })],
              [t('Link works until'), when(open.offerEndsAt)],
              [t('Allowed on'), open.allowedAt ? when(open.allowedAt) : t('Not yet')],
              [t('Works until'), open.expiresAt ? when(open.expiresAt) : t('When it is allowed')],
              [t('Last used'), when(open.lastUsedAt)],
              [t('Status'), <ShareStatus key="status" status={open.status} />],
              ...(open.endedBy ? [[t('Stopped by'), open.endedBy] as [string, string]] : []),
              ...(open.endedWhy ? [[t('Why it ended'), open.endedWhy] as [string, string]] : []),
            ]} />
          </DialogContent>
          <DialogActions>
            {OPEN.includes(open.status) && <Button color="error" onClick={() => void stop(open)}>{t('Stop')}</Button>}
            <Button variant="contained" color="inherit" onClick={() => setOpen(null)}>{t('Close')}</Button>
          </DialogActions>
        </Dialog>
      )}
    </Stack>
  );
}
