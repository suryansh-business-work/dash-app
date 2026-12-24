/** Public pages for partners: one click makes one from what Admin knows; partners ask for theirs in the Client portal. */
import { Empty, FormDialog, FormSelect, FormText, notifySuccess, rules, ScrollBox, SectionHeader, sectionPath, StatusChip, type Tone, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { documentPath, post, put, siteApi } from '../api.ts';
import { choices, day, Loaded, saving, useAct, useSite } from '../common.tsx';

type PartnerPage = { page: string; site: string; title: string; path: string; status: 'draft' | 'published' | 'hidden'; url: string; changes: boolean; updatedAt: string };
export type PartnerRow = { partner: string | null; name: string; kinds: string[]; works: boolean; asked: boolean; page: PartnerPage | null };
export type PartnerPagesAnswer = { items: PartnerRow[]; start: 'draft' | 'published' };
type Setup = { site: string; path: string; start: string; partnerAsks: string; alertEmail: string };
export type PartnerSetupAnswer = { setup: Setup & { version: number }; sites: { id: string; name: string }[]; canEdit: boolean };

const STATUS: Record<PartnerPage['status'], readonly [string, Tone]> = { draft: ['Draft', 'neutral'], published: ['Public', 'good'], hidden: ['Taken down', 'warn'] };
const START = [['draft', 'As a draft, to look at first'], ['published', 'Public at once']] as const;
const ASKS = [['off', 'No'], ['review', 'Yes, after someone looked at it'], ['publish', 'Yes, at once']] as const;
const SETUP = y.object({
  site: y.string().default(''), start: y.string().required(), partnerAsks: y.string().required(), alertEmail: rules.email(),
  path: rules.text(80).required('Enter a path').matches(/^\/[a-z0-9]+(?:[-/][a-z0-9]+)*$/, 'A path looks like /partners: lowercase, no trailing slash'),
});

export function PartnerPages({ title }: Readonly<{ title: string }>) {
  const { org, admin } = useSite();
  const act = useAct();
  const [settings, setSettings] = useState(false);
  const state = useApi<PartnerPagesAnswer>(siteApi(org, 'partner-pages'));
  const run = (work: () => Promise<unknown>, options: Parameters<typeof act>[1]) => void act(work, options).then((ok) => { if (ok) state.reload(); });
  const make = (row: PartnerRow, live: boolean) => run(() => post(org, 'partner-pages', { partner: row.partner }), {
    done: live ? `The page of ${row.name} is public` : `The page of ${row.name} is ready as a draft`,
  });
  const publish = (row: PartnerRow, page: PartnerPage) => run(() => post(org, `${documentPath('pages', page.page)}/publish`), {
    done: `The page of ${row.name} is public`, ask: { title: `Publish the page of ${row.name}?`, message: 'Visitors see the draft as it is now.', confirmLabel: 'Publish' },
  });
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="A public page for each partner, made from what Admin knows: the name, the kind of partner, since when, and their website. Their phone number and email are never on it."
        actions={admin && <Button variant="outlined" color="inherit" onClick={() => setSettings(true)}>Settings</Button>} />
      <Loaded state={state}>
        {({ items, start }) => (items.length === 0 ? <Empty>No partners yet. They come from Admin, Partners, when one is added or changed there.</Empty> : (
          <Paper variant="outlined">
            <ScrollBox label="Partner pages">
              <Table size="small" aria-label="Partner pages">
                <TableHead><TableRow><TableCell>Partner</TableCell><TableCell>Page</TableCell><TableCell>Status</TableCell><TableCell>Changed</TableCell><TableCell align="right">Actions</TableCell></TableRow></TableHead>
                <TableBody>
                  {items.map((row) => (
                    <TableRow key={row.partner ?? row.page!.page}>
                      <TableCell>
                        {row.name}
                        <Typography variant="caption" color="text.secondary" component="div">{[row.kinds.join(', '), row.asked && 'Asked for it', !row.works && 'Not active'].filter(Boolean).join(' · ')}</Typography>
                      </TableCell>
                      <TableCell>{row.page ? <code>{row.page.path}</code> : '—'}</TableCell>
                      <TableCell>{row.page ? <Standing page={row.page} /> : 'No page'}</TableCell>
                      <TableCell sx={{ whiteSpace: 'nowrap' }}>{day(row.page?.updatedAt)}</TableCell>
                      <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                        <RowActions row={row} onMake={() => make(row, start === 'published')} onPublish={publish} />
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </ScrollBox>
          </Paper>
        ))}
      </Loaded>
      {settings && <Settings onClose={() => setSettings(false)} onSaved={() => { setSettings(false); state.reload(); }} />}
    </Stack>
  );
}

function Standing({ page }: Readonly<{ page: PartnerPage }>) {
  const [label, tone] = STATUS[page.status];
  return (
    <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>
      <StatusChip label={label} tone={tone} />
      {page.changes && <StatusChip label="New draft" tone="info" />}
    </Stack>
  );
}

function RowActions({ row, onMake, onPublish }: Readonly<{ row: PartnerRow; onMake: () => void; onPublish: (row: PartnerRow, page: PartnerPage) => void }>) {
  const { org } = usePortal();
  const { page, name } = row;
  if (!page) return <Button size="small" variant="contained" onClick={onMake} aria-label={`Make a page for ${name}`}>Make a page</Button>;
  const design = new URLSearchParams({ site: page.site, tab: 'pages', doc: page.page });
  return (
    <>
      {(page.status !== 'published' || page.changes) && <Button size="small" onClick={() => onPublish(row, page)} aria-label={`Publish the page of ${name}`}>Publish</Button>}
      <Button size="small" component={RouterLink} to={`${sectionPath(org.slug, 'sites')}?${design}`} aria-label={`Design the page of ${name}`}>Design</Button>
      {page.status === 'published' && <Link href={page.url} target="_blank" rel="noopener noreferrer" aria-label={`Open the page of ${name}`} sx={{ ml: 1 }}>Open</Link>}
    </>
  );
}

function Settings({ onClose, onSaved }: Readonly<{ onClose: () => void; onSaved: () => void }>) {
  const { org } = useSite();
  const { data, error } = useApi<PartnerSetupAnswer>(siteApi(org, 'partner-page-setup'));
  const form = useSchemaForm(SETUP, {
    defaultValues: { site: '', path: '', start: 'draft', partnerAsks: 'off', alertEmail: '' } as Setup,
    values: data?.setup,
    onSubmit: async (values) => {
      await saving(put(org, 'partner-page-setup', { values, version: data!.setup.version }));
      notifySuccess('Settings saved.');
      onSaved();
    },
  });
  return (
    <FormDialog title="Partner page settings" onClose={onClose} form={form} disabled={!data}>
      {error && <Typography color="error" role="alert">{error.message}</Typography>}
      <FormSelect name="site" label="Site" none="The only site there is" options={(data?.sites ?? []).map((s) => ({ value: s.id, label: s.name }))} />
      <FormText name="path" label="Pages stand below" hint="Like /partners. Pages that are there already stay where they are." required />
      <FormSelect name="start" label="A page your team makes starts" options={choices(START)} />
      <FormSelect name="partnerAsks" label="May partners make their own page?" options={choices(ASKS)} hint="Partners do it in the Client portal" />
      <FormText name="alertEmail" label="Tell this address about pages that wait" hint="Leave it empty for no emails" />
    </FormDialog>
  );
}
