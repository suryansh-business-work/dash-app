/** Short and external links: the list, a new link, a link's click statistics, and the click privacy settings. */
import {
  canManage, errorMessage, Form, formatDateTime, FormDialog, FormNumber, FormSelect, FormSubmit, FormSwitch, FormText, listQuery, moduleApi, notifySuccess, OpenRow, qrSvg, ScrollBox, SectionHeader, Stat, TrendChart, useApi, useDebounced, usePortal, useConfirm, useSchemaForm, withQuery, type PortalRecord, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import MenuItem from '@mui/material/MenuItem';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Tabs from '@mui/material/Tabs';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import {
  createLink, deleteRecord, eraseClicks, linkStatsPath, num, policyPath, readLinkPage, rotateSalt, savePolicy, str, sweepNow, updateLink, updateRecord,
  type LinkDetail, type LinkPage, type LinkPolicy, type Page,
} from './api.ts';
import { choices, Empty, FormRecord, Loading, Problem, Status, useRun } from './common.tsx';
import { Journeys } from './Journeys.tsx';
import { linkSchema, MEDIUMS, policySchema, SOURCES } from './schemas.ts';

const label = (options: Array<[string, string]>, v: unknown) => options.find(([k]) => k === v)?.[1] ?? str(v);

export function Links({ title }: Readonly<{ title: string }>) {
  const [tab, setTab] = useState<'short' | 'external' | 'privacy'>('short');
  const [open, setOpen] = useState<string | null>(null);

  if (open) return <LinkDetailView id={open} onBack={() => setOpen(null)} />;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Track every channel with its own link: clicks, where they came from and on which device." />
      <Tabs value={tab} onChange={(_, v: 'short' | 'external' | 'privacy') => setTab(v)} aria-label="Links">
        <Tab value="short" label="Short links" />
        <Tab value="external" label="External links" />
        <Tab value="privacy" label="Privacy" />
      </Tabs>
      {tab === 'privacy' ? <Privacy /> : <LinkList kind={tab} onOpen={setOpen} />}
    </Stack>
  );
}

function LinkList({ kind, onOpen }: Readonly<{ kind: 'short' | 'external'; onOpen: (id: string) => void }>) {
  const { org } = usePortal();
  const [q, setQ] = useState('');
  const search = useDebounced(q, 300);
  const links = useApi<Page>(withQuery(moduleApi(org.slug, 'links'), listQuery({ q: search, filters: { kind }, pageSize: 100, sort: { field: 'createdAt', dir: 'desc' } })));
  const [creating, setCreating] = useState(false);
  const [made, setMade] = useState<string | null>(null);

  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
        <TextField label="Search by label, code or destination" value={q} onChange={(e) => setQ(e.target.value)} size="small" sx={{ flex: 1 }} />
        <Button variant="contained" onClick={() => setCreating(true)}>New short link</Button>
      </Stack>
      {made && <Alert severity="success" onClose={() => setMade(null)}>Link ready: {made}</Alert>}
      {links.loading && !links.data && <Loading />}
      {links.error && !links.data && <Problem error={links.error} retry={links.reload} />}
      {links.data && links.data.items.length === 0 && (
        <Empty>{kind === 'short' ? 'No short links yet. Create one to start tracking a channel.' : 'No external links yet. Links that lead to other sites appear here.'}</Empty>
      )}
      {links.data && links.data.items.length > 0 && (
        <Paper variant="outlined">
          <ScrollBox label="Links">
            <Table size="small" aria-label="Links">
              <TableHead>
                <TableRow>
                  <TableCell>Link</TableCell>
                  <TableCell>Where it lands</TableCell>
                  <TableCell>Created for</TableCell>
                  <TableCell>Medium</TableCell>
                  <TableCell>Campaign</TableCell>
                  <TableCell align="right">Clicks</TableCell>
                  <TableCell>Last click</TableCell>
                  <TableCell>Status</TableCell>
                </TableRow>
              </TableHead>
              <TableBody>
                {links.data.items.map((l) => {
                  const v = l.values;
                  return (
                    <OpenRow key={l.id} onOpen={() => onOpen(l.id)}>
                      <TableCell>
                        <Typography variant="body2">{str(v.label)}</Typography>
                        <Typography variant="caption" color="text.secondary">/{str(v.code)}</Typography>
                      </TableCell>
                      <TableCell sx={{ maxWidth: 240, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{str(v.destination)}</TableCell>
                      <TableCell>{v.channel === 'other' ? str(v.channelOther) : label(SOURCES, v.channel)}</TableCell>
                      <TableCell>{v.medium === 'other' ? str(v.mediumOther) : label(MEDIUMS, v.medium)}</TableCell>
                      <TableCell>{str(v.utmCampaign) || '—'}</TableCell>
                      <TableCell align="right">{num(v.clicks) ?? 0}</TableCell>
                      <TableCell>{str(v.lastClickAt) ? formatDateTime(str(v.lastClickAt)) : '—'}</TableCell>
                      <TableCell><Status value={v.active === false ? 'retired' : 'active'} /></TableCell>
                    </OpenRow>
                  );
                })}
              </TableBody>
            </Table>
          </ScrollBox>
        </Paper>
      )}
      {creating && (
        <LinkDialog
          onClose={() => setCreating(false)}
          onDone={(url) => {
            setCreating(false);
            setMade(url);
            links.reload();
          }}
        />
      )}
    </Stack>
  );
}

/** A new link, or another destination and name for one in use: its short address never changes. */
/** The card of the page a link leads to, read again when the address rests; null while it is read, '' when there is none to show. */
function useLinkPage(destination: string): LinkPage | null | '' {
  const { org } = usePortal();
  const url = useDebounced(destination.trim(), 600);
  const [read, setRead] = useState<{ url: string; page: LinkPage | '' }>({ url: '', page: '' });
  const asks = /^https:\/\/[^/\s]+\.[^\s]+$/.test(url);
  useEffect(() => {
    if (!asks) return undefined;
    let here = true;
    const keep = (page: LinkPage | '') => here && setRead({ url, page });
    readLinkPage(org.slug, url).then(keep, () => keep(''));
    return () => { here = false; };
  }, [asks, org.slug, url]);
  if (!asks) return '';
  return read.url === url ? read.page : null;
}

type OwnCard = Readonly<{ destination: string; name: string; title: string; text: string; image: string; onUse: (page: LinkPage) => void }>;

/** The card as chat apps show it: the link's own words when it has any, else what the page says of itself. */
function CardPreview({ destination, name, title, text, image, onUse }: OwnCard) {
  const page = useLinkPage(destination);
  const own = Boolean(title || text || image);
  const found = page || { title: '', description: '', image: '', site: '' };
  const card = own ? { title, description: text, image } : found;
  const bare = page === '' || !(found.title || found.image);
  return (
    <Stack spacing={1}>
      <Paper variant="outlined" role="group" aria-label="Card preview" sx={{ p: 2, overflowWrap: 'anywhere' }}>
        {card.image.startsWith('https://') && <Box component="img" key={card.image} src={card.image} alt="" sx={{ display: 'block', width: '100%', maxHeight: 180, objectFit: 'cover', borderRadius: 1, mb: 1 }} />}
        <Typography variant="body2" sx={{ fontWeight: 600 }}>{card.title || name || 'Title'}</Typography>
        {card.description && <Typography variant="body2">{card.description}</Typography>}
        <Typography variant="caption" color="text.secondary">{/^https?:\/\/([^/?#]+)/.exec(destination)?.[1] ?? 'your link'}</Typography>
      </Paper>
      {page === null && <Typography variant="body2" color="text.secondary" role="status">Reading the page…</Typography>}
      {page !== null && bare && destination.startsWith('https://') && <Typography variant="body2" color="text.secondary">The page shows no title or picture of its own that could be read. Write them above.</Typography>}
      {page && !bare && !own && <div><Button size="small" onClick={() => onUse(page)}>Change the page's title and picture</Button></div>}
    </Stack>
  );
}

export function LinkDialog({ link, start, onClose, onDone }: Readonly<{ link?: PortalRecord; start?: PortalRecord['values']; onClose: () => void; onDone: (shortUrl: string) => void }>) {
  const { org } = usePortal();
  const old = (k: string) => str((link?.values ?? start)?.[k]);
  const form = useSchemaForm(linkSchema, {
    defaultValues: { label: old('label'), destination: old('destination'), channel: old('channel'), channelOther: old('channelOther'), medium: old('medium'), mediumOther: old('mediumOther'), campaign: old('campaign'), code: '',
      previewTitle: old('previewTitle'), previewDescription: old('previewDescription'), previewImage: old('previewImage'),
    },
    onSubmit: async ({ label: name, destination, channel, medium, ...more }) => {
      const body = { label: name, destination, channel, medium, ...Object.fromEntries(Object.entries(more).filter(([, v]) => v)) };
      if (link) await updateLink(org.slug, link.id, body);
      onDone(link ? '' : (await createLink(org.slug, body)).shortUrl);
    },
  });
  const { channel, medium, previewTitle, previewDescription, previewImage, label: name, destination } = form.watch();
  const useCard = (page: LinkPage) => {
    const set = (field: 'previewTitle' | 'previewDescription' | 'previewImage', value: string, most: number) => form.setValue(field, value.slice(0, most), { shouldDirty: true, shouldValidate: true });
    set('previewTitle', page.title, 120);
    set('previewDescription', page.description, 300);
    set('previewImage', page.image, 2000);
  };
  return (
    <FormDialog
      title={link ? 'Change link' : 'New short link'}
      description={link ? 'What was shared or printed keeps working: only where it leads changes.' : 'One link per channel, so every click says where it came from.'}
      submitLabel={link ? 'Save link' : 'Create link'}
      onClose={onClose}
      form={form}
    >
      <FormText name="label" label="Label" />
      <FormText name="destination" label="Destination" placeholder="https://" />
      <FormSelect name="channel" label="Created for" options={choices(SOURCES)} />
      {channel === 'other' && <FormText name="channelOther" label="Which channel" />}
      <FormSelect name="medium" label="Medium" options={choices(MEDIUMS)} />
      {medium === 'other' && <FormText name="mediumOther" label="Which medium" />}
      <MoreFields title={t('How it looks when shared')}>
        <Stack spacing={2.5}>
          <FormText name="previewTitle" label="Title on the card (optional)" hint="For chat apps and social networks. Leave all three empty to show the page's own card." />
          <FormText name="previewDescription" label="Text on the card (optional)" multiline />
          <FormText name="previewImage" label="Picture on the card (optional)" placeholder="https://" />
          <CardPreview destination={destination} name={name.trim()} title={previewTitle.trim()} text={previewDescription.trim()} image={previewImage.trim()} onUse={useCard} />
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormRecord name="campaign" module="campaigns" label="Campaign" none="No campaign" hint="Adds its name to the address as utm_campaign." />
          {!link && <FormText name="code" label="Custom path (optional)" hint="Leave empty for a random 8-character path." />}
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

const BREAKDOWNS: Array<[string, string]> = [
  ['platform', 'Came from'], ['referrer', 'Referrer'], ['country', 'Country'], ['city', 'City'], ['device', 'Device'], ['os', 'Operating system'], ['browser', 'Browser'],
];

function LinkDetailView({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org, session } = usePortal();
  const [days, setDays] = useState(0);
  const detail = useApi<LinkDetail>(linkStatsPath(org.slug, id, days));
  const [dialog, setDialog] = useState<'erase' | 'edit' | 'qr' | null>(null);
  const confirm = useConfirm();
  const [note, setNote] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const manager = canManage(session, org);

  if (detail.loading && !detail.data) return <Loading />;
  if (detail.error && !detail.data) return <Problem error={detail.error} retry={detail.reload} />;
  if (!detail.data) return null;
  const { link, stats } = detail.data;
  const v = link.values;
  const active = v.active !== false;
  const { shortUrl } = detail.data;
  const run = async (what: () => Promise<void>) => {
    try {
      await what();
    } catch (e) {
      setProblem(errorMessage(e));
    }
  };
  const toggle = () => run(async () => {
    await updateRecord(org.slug, 'links', link, { active: !active });
    detail.reload();
  });
  const copy = () => run(async () => {
    await navigator.clipboard.writeText(shortUrl);
    setNote('Link copied');
  });
  const remove = () => run(async () => {
    if (!(await confirm({ title: 'Delete this link?', message: 'Whoever opens it lands nowhere. To keep its figures, retire it instead.', confirmLabel: 'Delete', destructive: true }))) return;
    await deleteRecord(org.slug, 'links', link);
    onBack();
  });

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={str(v.label)}
        description={shortUrl}
        actions={
          <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
            <Button onClick={onBack}>Back to links</Button>
            <Button onClick={() => void copy()}>Copy link</Button>
            <Button onClick={() => setDialog('qr')}>QR code</Button>
            <Button onClick={() => setDialog('edit')}>Edit</Button>
            <Button onClick={() => void toggle()}>{active ? 'Retire' : 'Reactivate'}</Button>
            {manager && <Button color="error" onClick={() => setDialog('erase')}>Erase click data</Button>}
            <Button color="error" onClick={() => void remove()}>Delete link</Button>
          </Stack>
        }
      />
      {note && <Alert severity="success" onClose={() => setNote(null)}>{note}</Alert>}
      {problem && <Alert severity="error" onClose={() => setProblem(null)}>{problem}</Alert>}
      <Typography variant="body2" color="text.secondary">Lands on {detail.data.tagged}</Typography>
      <TextField select label="Period" value={days} onChange={(e) => setDays(Number(e.target.value))} size="small" sx={{ width: 180 }}>
        <MenuItem value={0}>All time</MenuItem>
        <MenuItem value={7}>Last 7 days</MenuItem>
        <MenuItem value={30}>Last 30 days</MenuItem>
        <MenuItem value={90}>Last 90 days</MenuItem>
      </TextField>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(5, 1fr)' } }}>
        <Stat label="Total clicks" value={stats.totalClicks} />
        <Stat label="Unique visitors" value={stats.uniqueVisitors} />
        <Stat label="Countries" value={stats.countries} />
        <Stat label="Last click" value={stats.lastClick ? formatDateTime(new Date(stats.lastClick).toISOString()) : '—'} />
        <Stat label="Privacy-minimised" value={stats.minimised} hint="Clicks that asked not to be tracked" />
      </Box>
      {stats.totalClicks === 0 ? (
        <Empty>No clicks recorded yet.</Empty>
      ) : (
        <>
          <TrendChart title="Clicks per day" labels={stats.daily.map(([d]) => d)} series={[{ key: 'clicks', label: 'Clicks', data: stats.daily.map(([, n]) => n) }]} />
          <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: 'repeat(3, 1fr)' } }}>
            {BREAKDOWNS.map(([key, name]) => {
              const rows = stats.breakdowns[key] ?? [];
              return (
                <Paper key={key} variant="outlined" sx={{ p: 2 }}>
                  <Typography variant="h3" component="h3" gutterBottom>{name}</Typography>
                  {rows.length === 0 ? <Empty>Not recorded.</Empty> : (
                    <ScrollBox label={name}>
                      <Table size="small" aria-label={name}>
                        <TableBody>
                          {rows.map(([k, n]) => (
                            <TableRow key={k}><TableCell>{k}</TableCell><TableCell align="right">{n}</TableCell></TableRow>
                          ))}
                        </TableBody>
                      </Table>
                    </ScrollBox>
                  )}
                </Paper>
              );
            })}
          </Box>
          <Journeys link={id} days={days} />
        </>
      )}
      {dialog === 'qr' && <QrDialog address={shortUrl} name={str(v.code)} onClose={() => setDialog(null)} />}
      {dialog === 'edit' && (
        <LinkDialog
          link={link}
          onClose={() => setDialog(null)}
          onDone={() => {
            setDialog(null);
            setNote('Link saved');
            detail.reload();
          }}
        />
      )}
      {dialog === 'erase' && (
        <FormDialog
          title="Erase every click on this link?"
          description="The click history of this link is deleted for good. The link itself keeps working."
          submitLabel="Erase clicks"
          busyLabel="Erasing…"
          danger
          onClose={() => setDialog(null)}
          onSubmit={async () => {
            const r = await eraseClicks(org.slug, id);
            setDialog(null);
            setNote(`${r.erased} clicks erased`);
            detail.reload();
          }}
        >
          <Typography variant="body2">{str(v.label)}</Typography>
        </FormDialog>
      )}
    </Stack>
  );
}

/** The link as a QR code for print: made here in the browser and downloaded as a drawing that stays sharp at any size. */
export function QrDialog({ address, name, onClose }: Readonly<{ address: string; name: string; onClose: () => void }>) {
  const picture = `data:image/svg+xml;utf8,${encodeURIComponent(qrSvg(address))}`;
  return (
    <Dialog open onClose={onClose} aria-labelledby="qr-title">
      <DialogTitle id="qr-title">QR code</DialogTitle>
      <DialogContent>
        <Box component="img" src={picture} alt={`QR code for ${address}`} sx={{ display: 'block', width: 260, maxWidth: '100%', mx: 'auto' }} />
        <Typography variant="body2" sx={{ mt: 1, overflowWrap: 'anywhere' }}>{address}</Typography>
      </DialogContent>
      <DialogActions>
        <Button component="a" href={picture} download={`${name}.svg`}>Download</Button>
        <Button onClick={onClose}>Close</Button>
      </DialogActions>
    </Dialog>
  );
}

export function Privacy() {
  const { org, session } = usePortal();
  const pol = useApi<LinkPolicy>(policyPath(org.slug));
  const manager = canManage(session, org);
  const [busy, run] = useRun();
  const p = pol.data;
  const form = useSchemaForm(policySchema, {
    defaultValues: { retentionDays: '', honourConsent: true, blockedDomains: '', ownDomains: '' },
    values: p ? { retentionDays: String(p.retentionDays), honourConsent: p.honourConsent, blockedDomains: p.blockedDomains.join('\n'), ownDomains: p.ownDomains.join('\n') } : undefined,
    onSubmit: async (values) => {
      await savePolicy(org.slug, values);
      notifySuccess('Privacy settings saved');
      pol.reload();
    },
  });
  if (!p) return pol.error ? <Problem error={pol.error} retry={pol.reload} /> : <Loading />;
  const start = (work: () => Promise<unknown>, done?: string) => void run(work, done).then(pol.reload);
  const locked = { disabled: !manager };
  return (
    <Stack spacing={2}>
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr 1fr', md: 'repeat(4, 1fr)' } }}>
        <Stat label="Clicks stored" value={p.stored} />
        <Stat label="Past retention" value={p.pastRetention} hint="Deleted at the next sweep" />
        <Stat label="Minimised" value={p.minimised} />
        <Stat label="Address salt rotated" value={p.saltRotatedAt ? formatDateTime(p.saltRotatedAt) : '—'} />
      </Box>
      <Paper variant="outlined" sx={{ p: 2 }}>
        <Form form={form} label="Click privacy">
          <FormNumber name="retentionDays" label="Keep clicks for (days)" hint="From 30 to 1095 days." sx={{ maxWidth: 260 }} {...locked} />
          <FormSwitch name="honourConsent" label="Honour Do Not Track and Global Privacy Control" {...locked} />
          <FormText name="blockedDomains" label="Blocked domains" hint="One domain per line. Links to them are refused." multiline minRows={2} {...locked} />
          <FormText name="ownDomains" label="Own domains" hint="One domain per line. Links to them count as your own site." multiline minRows={2} {...locked} />
          {manager ? (
            <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
              <FormSubmit>Save privacy settings</FormSubmit>
              <Button disabled={busy} onClick={() => start(async () => notifySuccess(`${(await sweepNow(org.slug)).deleted} clicks deleted`))}>Run retention sweep now</Button>
              <Button disabled={busy} onClick={() => start(() => rotateSalt(org.slug), 'Address salt rotated')}>Rotate address salt</Button>
            </Stack>
          ) : (
            <Typography variant="body2" color="text.secondary">Only an owner or admin can change these settings.</Typography>
          )}
        </Form>
      </Paper>
    </Stack>
  );
}
