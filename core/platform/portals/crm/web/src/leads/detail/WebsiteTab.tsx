/**
 * The lead page's Website tab: "Scrape pages" discovers up to N pages of the lead's site
 * (1 to 200, its sitemap first, else the homepage's links, same site only); the table lists each page's URL, title
 * and state; "Fetch content" reads one page and "Fetch all" reads every unfetched page one after another; "View
 * content" shows the text saved for Ask AI; a page can be removed. The lead's location shows on a Google map.
 */
import {
  Empty, errorMessage, formatDateTime, FormDialog, FormNumber, Loading, notifyError, notifySuccess, Problem, ScrollBox, StatusChip, type Tone, useApi, useConfirm, usePortal,
  useSchemaForm,
} from '@dashapp/platform-ui';
import DeleteOutline from '@mui/icons-material/DeleteOutlined';
import DownloadOutlined from '@mui/icons-material/DownloadOutlined';
import VisibilityOutlined from '@mui/icons-material/VisibilityOutlined';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import IconButton from '@mui/material/IconButton';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Tooltip from '@mui/material/Tooltip';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { pagesSchema } from '../../schemas.ts';
import { FindEmailsButton } from '../../shared/FindEmails.tsx';
import { MapEmbed } from './ProfileTabs.tsx';
import { deleteWebsitePage, fetchPageContent, scrapeWebsite, websitePagesPath, type WebsitePage, type WebsitePages } from './tabsApi.ts';

const STATE: Record<WebsitePage['status'], { label: string; tone: Tone }> = {
  DISCOVERED: { label: 'Not fetched', tone: 'neutral' },
  FETCHED: { label: 'Fetched', tone: 'good' },
  ERROR: { label: 'Error', tone: 'bad' },
};

function ScrapeDialog({ limits, onClose, onScrape }: Readonly<{ limits: WebsitePages['limit']; onClose: () => void; onScrape: (limit: number) => Promise<void> }>) {
  const form = useSchemaForm(pagesSchema(limits), { defaultValues: { limit: limits.initial }, onSubmit: ({ limit }) => onScrape(limit) });
  return (
    <FormDialog
      title="Scrape website pages"
      description="Finds the site's pages from its sitemap, or from the links on its homepage, and saves them here. Only pages on the lead's own site are kept."
      submitLabel="Scrape pages"
      busyLabel="Scraping…"
      onClose={onClose}
      form={form}
    >
      <FormNumber name="limit" label="Max pages to discover" hint={`Between ${limits.min} and ${limits.max}.`} slotProps={{ htmlInput: { min: limits.min, max: limits.max } }} />
    </FormDialog>
  );
}

function ContentDialog({ page, onClose, onRefetch }: Readonly<{ page: WebsitePage; onClose: () => void; onRefetch: () => void }>) {
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="md" aria-labelledby="content-title">
      <DialogTitle id="content-title">{page.title || page.url}</DialogTitle>
      <DialogContent dividers>
        <Stack spacing={1}>
          <Link href={page.url} target="_blank" rel="noopener noreferrer" variant="body2">{page.url}</Link>
          <Typography variant="caption" color="text.secondary">{page.contentChars.toLocaleString()} characters extracted{page.fetchedAt ? ` · ${formatDateTime(page.fetchedAt)}` : ''}</Typography>
          {page.contentText
            ? <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', maxHeight: '60vh', overflow: 'auto' }}>{page.contentText}</Typography>
            : <Typography variant="body2" color="text.secondary">No content was extracted from this page.</Typography>}
        </Stack>
      </DialogContent>
      <DialogActions>
        <Button color="inherit" onClick={onRefetch}>Re-fetch content</Button>
        <Button color="inherit" onClick={onClose}>Close</Button>
      </DialogActions>
    </Dialog>
  );
}

export function WebsiteTab({ leadId, mapQuery, onChanged }: Readonly<{ leadId: string; mapQuery: string; onChanged: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const data = useApi<WebsitePages>(websitePagesPath(org.slug, leadId));
  const [scraping, setScraping] = useState(false);
  const [viewing, setViewing] = useState<WebsitePage | null>(null);
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);

  if (data.loading && !data.data) return <Loading />;
  if (data.error && !data.data) return <Problem error={data.error} retry={data.reload} />;
  const { website, pages, limit } = data.data!;
  const unfetched = pages.filter((p) => p.status !== 'FETCHED');

  const fetchOne = async (p: WebsitePage, quiet = false): Promise<WebsitePage | null> => {
    setBusy((b) => new Set(b).add(p.id));
    try {
      const saved = await fetchPageContent(org.slug, p.id);
      if (!quiet) {
        if (saved.status === 'FETCHED') notifySuccess('Content fetched.');
        else notifyError(saved.error ?? 'The page could not be read.');
      }
      return saved;
    } catch (e) {
      if (!quiet) notifyError(errorMessage(e));
      return null;
    } finally {
      setBusy((b) => { const n = new Set(b); n.delete(p.id); return n; });
    }
  };

  const fetchAll = async () => {
    setProgress({ done: 0, total: unfetched.length });
    for (const [i, p] of unfetched.entries()) {
      await fetchOne(p, true);
      setProgress({ done: i + 1, total: unfetched.length });
    }
    setProgress(null);
    notifySuccess('Fetched every page.');
    data.reload();
  };

  const remove = async (p: WebsitePage) => {
    if (!(await confirm({ title: 'Delete page?', message: `Remove "${p.url}" from the saved pages?`, confirmLabel: 'Delete', destructive: true }))) return;
    try { await deleteWebsitePage(org.slug, p.id); notifySuccess('Page removed.'); data.reload(); } catch (e) { notifyError(errorMessage(e)); }
  };

  return (
    <Stack spacing={2}>
      {!website ? (
        <Empty>This lead has no website on record. Add one via Edit first.</Empty>
      ) : (
        <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5} sx={{ alignItems: { sm: 'center' } }}>
          <Typography variant="body2" color="text.secondary" sx={{ flexGrow: 1 }}>
            Pages of <Link href={/^https?:\/\//i.test(website) ? website : `https://${website}`} target="_blank" rel="noopener noreferrer">{website}</Link>, saved as text for Ask AI and quality checks.
          </Typography>
          <FindEmailsButton module="leads" id={leadId} onKept={onChanged} />
          <Button variant="contained" color="inherit" onClick={() => setScraping(true)} disabled={progress !== null}>Scrape pages</Button>
          <Button variant="outlined" color="inherit" disabled={unfetched.length === 0 || progress !== null} onClick={() => void fetchAll()}>
            {progress ? `Fetching ${progress.done}/${progress.total}` : `Fetch all (${unfetched.length})`}
          </Button>
        </Stack>
      )}
      {website && pages.length === 0 && <Empty>No pages saved yet. Click “Scrape pages” to discover the site’s pages.</Empty>}
      {pages.length > 0 && (
        <ScrollBox label="Website pages">
          <Table size="small" aria-label="Website pages">
            <TableHead>
              <TableRow>
                <TableCell>URL</TableCell>
                <TableCell>Title</TableCell>
                <TableCell>State</TableCell>
                <TableCell align="right">Actions</TableCell>
              </TableRow>
            </TableHead>
            <TableBody>
              {pages.map((p) => (
                <TableRow key={p.id}>
                  <TableCell sx={{ maxWidth: 320, wordBreak: 'break-all' }}><Link href={p.url} target="_blank" rel="noopener noreferrer">{p.url}</Link></TableCell>
                  <TableCell>{p.title ?? '—'}</TableCell>
                  <TableCell>
                    <StatusChip label={STATE[p.status].label} tone={STATE[p.status].tone} />
                    {p.status === 'FETCHED' && <Typography variant="caption" color="text.secondary" sx={{ display: 'block' }}>{p.contentChars.toLocaleString()} chars</Typography>}
                    {p.status === 'ERROR' && p.error && <Typography variant="caption" color="error" sx={{ display: 'block' }}>{p.error}</Typography>}
                  </TableCell>
                  <TableCell align="right" sx={{ whiteSpace: 'nowrap' }}>
                    <Tooltip title="Fetch content"><span><IconButton aria-label={`Fetch content of ${p.url}`} disabled={busy.has(p.id) || progress !== null} onClick={() => void fetchOne(p).then(() => data.reload())}><DownloadOutlined fontSize="small" /></IconButton></span></Tooltip>
                    <Tooltip title="View content"><span><IconButton aria-label={`View content of ${p.url}`} disabled={p.status !== 'FETCHED'} onClick={() => setViewing(p)}><VisibilityOutlined fontSize="small" /></IconButton></span></Tooltip>
                    <Tooltip title="Delete page"><IconButton aria-label={`Delete ${p.url}`} onClick={() => void remove(p)}><DeleteOutline fontSize="small" /></IconButton></Tooltip>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </ScrollBox>
      )}
      {mapQuery && (
        <Stack spacing={1}>
          <Typography variant="subtitle2" component="h3">Location</Typography>
          <MapEmbed query={mapQuery} />
        </Stack>
      )}
      {scraping && (
        <ScrapeDialog
          limits={limit}
          onClose={() => setScraping(false)}
          onScrape={async (n) => {
            const r = await scrapeWebsite(org.slug, leadId, n);
            notifySuccess(`Found ${r.discovered} page${r.discovered === 1 ? '' : 's'}, ${r.saved} new.`);
            setScraping(false);
            data.reload();
          }}
        />
      )}
      {viewing && (
        <ContentDialog page={viewing} onClose={() => setViewing(null)} onRefetch={() => void fetchOne(viewing).then((p) => { if (p) setViewing(p); data.reload(); })} />
      )}
    </Stack>
  );
}
