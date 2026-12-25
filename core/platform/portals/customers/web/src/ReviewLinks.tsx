/** Links and QR codes that ask guests for a review: how often each was opened, and the codes to print. */
import { act, Empty, Loaded, Page, QrCode, Rows, UrlTabs, useApi, useDesk } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import type { ReviewLink } from './api.ts';
import { Everything } from './common.tsx';

type Shown = Readonly<{ links: ReviewLink[]; org: string }>;
const address = (org: string, link: ReviewLink) => `${window.location.origin}/r/${org}/${link.code}`;
/** What a guest finds, or why not. */
const leads = (l: ReviewLink) => (l.active ? l.google && 'Google and you' || 'Only you: the place has no Google page yet' : 'Not in use');

function Counts({ links, org }: Shown) {
  const copy = (l: ReviewLink) => act(() => navigator.clipboard.writeText(address(org, l)), 'Link copied.');
  return (
    <Rows
      label="Review links" empty="No link yet. Make the first one under All links." rows={links} id={(l) => l.id}
      columns={[
        { label: 'Where it hangs', cell: (l) => l.name }, { label: 'Place', cell: (l) => l.place ?? '—' }, { label: 'Leads to', cell: leads },
        { label: 'Opened', cell: (l) => l.counts.scans, end: true }, { label: 'Chose stars', cell: (l) => l.counts.stars, end: true },
        { label: 'Went to Google', cell: (l) => l.counts.google, end: true }, { label: 'Told you privately', cell: (l) => l.counts.private, end: true },
        { label: 'Link', cell: (l) => <Button size="small" aria-label={`Copy the link of ${l.name}`} disabled={!l.active} onClick={() => void copy(l)}>Copy</Button>, end: true },
      ]}
    />
  );
}

function Codes({ links, org }: Shown) {
  const used = links.filter((l) => l.active);
  if (used.length === 0) return <Empty>No link is in use.</Empty>;
  return (
    <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: 'repeat(auto-fill, minmax(240px, 1fr))' }}>
      {used.map((l) => (
        <Stack key={l.id} role="group" aria-label={l.name} spacing={1} sx={{ alignItems: 'center', textAlign: 'center', p: 2, border: 1, borderColor: 'divider', borderRadius: 1, breakInside: 'avoid' }}>
          <Typography variant="h5" component="h2">{l.place}</Typography>
          <QrCode text={address(org, l)} size={160} label={`QR code of ${l.name}`} />
          <Typography>How was it? Scan to tell us</Typography>
          <Typography variant="caption" color="text.secondary">{l.name}</Typography>
        </Stack>
      ))}
    </Box>
  );
}

export function ReviewLinks({ title }: Readonly<{ title: string }>) {
  const { api, go, org, parts } = useDesk('review-links');
  const state = useApi<{ links: ReviewLink[] }>(api('review-links'));
  const codes = parts[0] === 'codes';
  return (
    <Page
      title={codes ? 'QR codes' : title} description={codes ? 'Print them and put them where guests see them.' : 'Every guest is shown the way to Google, happy or not: Google forbids asking only the happy ones.'}
      actions={codes
        ? <><Button color="inherit" onClick={() => go('')}>Back to the links</Button><Button variant="contained" onClick={() => window.print()}>Print</Button></>
        : <Button variant="outlined" color="inherit" onClick={() => go('/codes')}>QR codes</Button>}
    >
      {codes ? <Loaded state={state}>{({ links }) => <Codes links={links} org={org} />}</Loaded> : (
        <UrlTabs
          label="Review links"
          items={[
            { value: 'counts', label: 'How they do', content: <Loaded state={state}>{({ links }) => <Counts links={links} org={org} />}</Loaded> },
            { value: 'all', label: 'All links', content: <Everything module="review-links" title="All links" /> },
          ]}
        />
      )}
    </Page>
  );
}
