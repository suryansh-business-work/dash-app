/** What visitors chose in the cookie box, and each site's box: on or off, its policy link, the domain whose subdomains share one choice, and its words. */
import { FormDialog, FormSwitch, FormText, notifySuccess, Stat, StatusChip, useApi, useSchemaForm } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableContainer from '@mui/material/TableContainer';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { put, siteApi, type ConsentChoice, type ConsentOverview, type ConsentSite } from '../api.ts';
import { Choice, Loaded, Nothing, useAct, useSite } from '../common.tsx';
import { consentSchema } from '../schemas.ts';
import { PERIODS } from './periods.ts';

const CHOICES: Record<string, string> = { 'accept-all': 'Accepted all', 'reject-all': 'Rejected all', custom: 'Customised' };
const share = (part: number, whole: number) => (whole === 0 ? '–' : `${Math.round((part / whole) * 100)}%`);
const when = (iso: string) => iso.slice(0, 16).replace('T', ' ');

export function Consent() {
  const { org } = useSite();
  const [days, setDays] = useState('30');
  const state = useApi<ConsentOverview>(siteApi(org, `consent?days=${days}`));
  return (
    <Stack spacing={2}>
      <Choice label="Counted over" value={days} onChange={setDays} options={PERIODS} />
      <Loaded state={state}>
        {(data) => (
          <>
            <Box sx={{ display: 'grid', gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' }, gap: 1.5 }}>
              <Stat label="Answers" value={data.totals.answers} />
              <Stat label="Accepted all" value={data.totals.acceptAll} />
              <Stat label="Rejected all" value={data.totals.rejectAll} />
              <Stat label="Allowed analytics" value={share(data.totals.analytics, data.totals.answers)} />
              <Stat label="Allowed marketing" value={share(data.totals.marketing, data.totals.answers)} />
            </Box>
            <Sites sites={data.sites} onChanged={state.reload} />
            <Recent recent={data.recent} />
          </>
        )}
      </Loaded>
    </Stack>
  );
}

function Sites({ sites, onChanged }: Readonly<{ sites: ConsentSite[]; onChanged: () => void }>) {
  const { org } = useSite();
  const act = useAct();
  const [editing, setEditing] = useState<ConsentSite | null>(null);
  if (sites.length === 0) return <Nothing>No site yet. Make one under Sites.</Nothing>;
  const toggle = async (s: ConsentSite, enabled: boolean) => {
    const body = { enabled, policyUrl: s.policyUrl ?? '', cookieDomain: s.cookieDomain ?? '', message: s.message ?? '' };
    const ok = await act(() => put(org, `consent/sites/${encodeURIComponent(s.id)}`, body), { done: enabled ? `${s.name ?? s.key} asks its visitors` : `${s.name ?? s.key} no longer asks` });
    if (ok) onChanged();
  };
  return (
    <Stack spacing={1}>
      <Typography variant="subtitle2" component="h3">Sites</Typography>
      <Typography variant="body2" color="text.secondary">A site that asks shows Accept all, Reject all and Customise. Analytics and marketing stay off until a visitor allows them, and a "Privacy choices" link at the foot of every page opens the choice again. Mark a script type="text/plain" data-consent="analytics" (or "marketing") in the site's code and it starts only after that is allowed.</Typography>
      <TableContainer component={Paper} variant="outlined">
        <Table size="small" aria-label="Sites">
          <TableHead>
            <TableRow>
              <TableCell>Site</TableCell><TableCell>Asks visitors</TableCell><TableCell>Policy</TableCell><TableCell>Shared with</TableCell>
              <TableCell align="right">Answers</TableCell><TableCell align="right">Accepted all</TableCell><TableCell align="right">Rejected all</TableCell><TableCell align="right">Customised</TableCell>
              <TableCell />
            </TableRow>
          </TableHead>
          <TableBody>
            {sites.map((s) => {
              const name = s.name ?? s.key;
              return (
                <TableRow key={s.id}>
                  <TableCell>{name}</TableCell>
                  <TableCell><Switch checked={s.enabled} onChange={(e) => void toggle(s, e.target.checked)} slotProps={{ input: { 'aria-label': `${name} asks its visitors` } }} /></TableCell>
                  <TableCell>{s.policyUrl ?? '–'}</TableCell>
                  <TableCell>{s.cookieDomain ? `*.${s.cookieDomain}` : 'This address only'}</TableCell>
                  <TableCell align="right">{s.totals.answers}</TableCell>
                  <TableCell align="right">{s.totals.acceptAll}</TableCell>
                  <TableCell align="right">{s.totals.rejectAll}</TableCell>
                  <TableCell align="right">{s.totals.custom}</TableCell>
                  <TableCell><Button size="small" aria-label={`Settings of ${name}`} onClick={() => setEditing(s)}>Settings</Button></TableCell>
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
      </TableContainer>
      {editing && <SiteDialog site={editing} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); onChanged(); }} />}
    </Stack>
  );
}

function SiteDialog({ site, onClose, onSaved }: Readonly<{ site: ConsentSite; onClose: () => void; onSaved: () => void }>) {
  const { org } = useSite();
  const form = useSchemaForm(consentSchema, {
    defaultValues: { enabled: site.enabled, policyUrl: site.policyUrl ?? '', cookieDomain: site.cookieDomain ?? '', message: site.message ?? '' },
    onSubmit: async (values) => {
      await put(org, `consent/sites/${encodeURIComponent(site.id)}`, { enabled: values.enabled, policyUrl: values.policyUrl ?? '', cookieDomain: values.cookieDomain ?? '', message: values.message ?? '' });
      notifySuccess('Saved.');
      onSaved();
    },
  });
  return (
    <FormDialog title={`${site.name ?? site.key}: cookie box`} submitLabel="Save" onClose={onClose} form={form}>
      <FormSwitch name="enabled" label="Ask visitors about cookies and tracking" />
      <FormText name="policyUrl" label="Privacy policy link" hint="A page of the site like /privacy, or a full web address." />
      <FormText name="cookieDomain" label="Share the choice with subdomains of" hint="Like example.com: one choice then holds on www.example.com, shop.example.com and the rest. Blank keeps it to this address." />
      <FormText name="message" label="Words above the choices" hint="Blank uses the standard words." multiline minRows={3} />
    </FormDialog>
  );
}

function Recent({ recent }: Readonly<{ recent: ConsentChoice[] }>) {
  if (recent.length === 0) return <Nothing>No visitor has made a choice yet.</Nothing>;
  return (
    <Stack spacing={1}>
      <Typography variant="subtitle2" component="h3">Latest choices</Typography>
      <Typography variant="body2" color="text.secondary">A choice keeps only a random id from the visitor's own cookie, the site, what was allowed and when. No name, address or browser.</Typography>
      <TableContainer component={Paper} variant="outlined">
        <Table size="small" aria-label="Latest choices">
          <TableHead><TableRow><TableCell>When</TableCell><TableCell>Site</TableCell><TableCell>Choice</TableCell><TableCell>Analytics</TableCell><TableCell>Marketing</TableCell><TableCell>Visitor</TableCell></TableRow></TableHead>
          <TableBody>
            {recent.map((c) => (
              <TableRow key={`${c.at}-${c.visitor}-${c.choice}`}>
                <TableCell>{when(c.at)}</TableCell>
                <TableCell>{c.site}</TableCell>
                <TableCell>{CHOICES[c.choice] ?? c.choice}</TableCell>
                <TableCell><StatusChip label={c.analytics ? 'Allowed' : 'Off'} tone={c.analytics ? 'good' : 'neutral'} /></TableCell>
                <TableCell><StatusChip label={c.marketing ? 'Allowed' : 'Off'} tone={c.marketing ? 'good' : 'neutral'} /></TableCell>
                <TableCell sx={{ fontFamily: 'monospace' }}>{c.visitor}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </TableContainer>
    </Stack>
  );
}
