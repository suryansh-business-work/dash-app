import {
  canManage, Card, FormDialog, FormSwitch, FormText, notifySuccess, recordApi, request, ScrollBox, SectionHeader, sectionPath, StatusChip, useApi, usePortal, useSchemaForm, moduleApi, y,
  type PortalRecord, type RecordPage,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { Loaded } from './Shared.tsx';

const schema = y.object({
  googleTag: y.string().trim().uppercase().default('').matches(/^(G|GT|AW)-[A-Z0-9]{4,20}$/, { message: 'Use the tag’s id as Google shows it, like G-AB12CD34EF', excludeEmptyString: true })
    .when('googleTagOn', ([on], s) => (on ? s.required('Write the tag’s id first') : s)),
  googleTagOn: y.boolean().defined(),
});

function TagDialog({ site, onClose, onSaved }: Readonly<{ site: PortalRecord; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const name = String(site.values.name);
  const form = useSchemaForm(schema, {
    defaultValues: { googleTag: String(site.values.googleTag ?? ''), googleTagOn: site.values.googleTagOn === true },
    onSubmit: async (values) => {
      await request(recordApi(org.slug, 'sources', site.id), { method: 'PUT', body: { values: { ...site.values, ...values }, version: site.version } });
      notifySuccess(values.googleTagOn ? `${name} loads the Google tag within an hour.` : `${name} does not load a Google tag.`);
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title={`Google tag of ${name}`} submitLabel="Save tag" maxWidth="xs" form={form} onClose={onClose}>
      <FormText name="googleTag" label="Tag id" placeholder="G-AB12CD34EF" hint="In Google Analytics: Admin, Data streams, your website, Measurement ID." />
      <FormSwitch name="googleTagOn" label="Load it on the site" hint="Only for visitors who may be tracked." />
    </FormDialog>
  );
}

const stateOf = (site: PortalRecord): [string, 'good' | 'warn' | 'neutral'] => {
  if (site.values.googleTagOn !== true) return ['Off', 'neutral'];
  return site.values.status === 'paused' ? ['Paused with its source', 'warn'] : ['On', 'good'];
};

/** Google tags: which websites load one through the tracking script that is already on them. */
export function GoogleTags({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const manager = canManage(session, org);
  const sources = useApi<RecordPage>(`${moduleApi(org.slug, 'sources')}?pageSize=100`);
  const [editing, setEditing] = useState<PortalRecord | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Google Analytics or Google Ads on your websites, without changing them: the tracking script that is already there loads the tag." />
      <Loaded state={sources}>
        {(d) => {
          const sites = d.items.filter((s) => s.values.kind === 'website' || s.values.kind === 'web-app');
          return (
            <Card title="Websites">
              {sites.length === 0 ? (
                <Typography variant="body2" color="text.secondary">No website yet. <Link component={RouterLink} to={sectionPath(org.slug, 'tracking')}>Add one under Tracking setup.</Link></Typography>
              ) : (
                <ScrollBox label="Websites">
                  <Table size="small" aria-label="Websites">
                    <TableHead><TableRow><TableCell>Website</TableCell><TableCell>Tag</TableCell><TableCell>Status</TableCell><TableCell /></TableRow></TableHead>
                    <TableBody>
                      {sites.map((s) => (
                        <TableRow key={s.id}>
                          <TableCell>{String(s.values.name)}</TableCell>
                          <TableCell>{String(s.values.googleTag || '—')}</TableCell>
                          <TableCell><StatusChip label={stateOf(s)[0]} tone={stateOf(s)[1]} /></TableCell>
                          <TableCell align="right">{manager && <Button color="inherit" sx={{ minHeight: 44 }} aria-label={`Change the Google tag of ${String(s.values.name)}`} onClick={() => setEditing(s)}>Change</Button>}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </ScrollBox>
              )}
            </Card>
          );
        }}
      </Loaded>
      <Card title="Good to know">
        <Typography component="ul" variant="body2" sx={{ m: 0, pl: 2.5 }}>
          <li>Visitors who said no to tracking, or whose browser asks not to be tracked, never load the tag.</li>
          <li>A page that already loads this tag itself does not load it twice.</li>
          <li>If your website limits where scripts come from (a content security policy), allow https://www.googletagmanager.com and https://*.google-analytics.com.</li>
        </Typography>
      </Card>
      {editing && <TagDialog site={editing} onClose={() => setEditing(null)} onSaved={sources.reload} />}
    </Stack>
  );
}
