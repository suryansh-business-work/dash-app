/** Banner results: every top strip and page banner with its tracking id, whether it is on, its priority and what visitors who allowed analytics did; and what visitors chose in the cookie box. */
import { SectionHeader, StatusChip, useApi } from '@dashapp/platform-ui';
import ContentCopy from '@mui/icons-material/ContentCopy';
import Alert from '@mui/material/Alert';
import IconButton from '@mui/material/IconButton';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Tab from '@mui/material/Tab';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableContainer from '@mui/material/TableContainer';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { post, siteApi, txt, type BannerRow, type BannerTable } from '../api.ts';
import { Choice, Loaded, Nothing, useAct, useSite } from '../common.tsx';
import { Consent } from './Consent.tsx';
import { PERIODS } from './periods.ts';

export const PRIORITY_MOST = 9999;

export function BannerResults({ title }: Readonly<{ title: string }>) {
  const [tab, setTab] = useState<'banners' | 'consent'>('banners');
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Top strips and page banners: where they show, what visitors did with them, and the cookie box that decides who is counted. Make and change them under Offers and banners." />
      <Tabs value={tab} onChange={(_, v: typeof tab) => setTab(v)} aria-label="Banner results">
        <Tab value="banners" label="Banners" />
        <Tab value="consent" label="Visitor choices" />
      </Tabs>
      {tab === 'banners' ? <Banners /> : <Consent />}
    </Stack>
  );
}

const percent = (n: number) => `${n.toLocaleString('en', { maximumFractionDigits: 2 })}%`;

function Banners() {
  const { org } = useSite();
  const [days, setDays] = useState('30');
  const state = useApi<BannerTable>(siteApi(org, `banners?days=${days}`));
  return (
    <Stack spacing={2}>
      <Choice label="Counted over" value={days} onChange={setDays} options={PERIODS} />
      <Alert severity="info">Only visitors who allowed analytics are counted, so a site needs its cookie box turned on (see Visitor choices). Clicks count every click on a banner; link clicks and terms clicks are the clicks on its link and its terms link. CTR is clicks for every hundred impressions.</Alert>
      <Loaded state={state}>
        {(data) => (data.rows.length === 0
          ? <Nothing>No top strip or page banner yet. Make the first under Offers and banners.</Nothing>
          : <Rows rows={data.rows} onChanged={state.reload} />)}
      </Loaded>
    </Stack>
  );
}

function Rows({ rows, onChanged }: Readonly<{ rows: BannerRow[]; onChanged: () => void }>) {
  const { org } = useSite();
  const act = useAct();
  const toggle = async (r: BannerRow, enabled: boolean) => {
    const ok = await act(() => post(org, `banners/${encodeURIComponent(r.banner.id)}/enabled`, { enabled }), { done: enabled ? `${txt(r.banner, 'title')} is on` : `${txt(r.banner, 'title')} is off` });
    if (ok) onChanged();
  };
  const move = async (r: BannerRow, step: 1 | -1) => {
    const priority = (typeof r.banner.values.priority === 'number' ? r.banner.values.priority : 0) + step;
    const ok = await act(() => post(org, `banners/${encodeURIComponent(r.banner.id)}/priority`, { priority }), { done: `${txt(r.banner, 'title')} is at priority ${priority}` });
    if (ok) onChanged();
  };
  const copy = (id: string) => void act(() => navigator.clipboard.writeText(id), { done: 'Copied' });
  return (
    <TableContainer component={Paper} variant="outlined">
      <Table size="small" aria-label="Banners">
        <TableHead>
          <TableRow>
            {['Priority', 'Tracking id', 'Banner', 'Sites', 'On'].map((h) => <TableCell key={h}>{h}</TableCell>)}
            {['Impressions', 'Clicks', 'Link clicks', 'Terms clicks', 'Closes', 'CTR'].map((h) => <TableCell key={h} align="right">{h}</TableCell>)}
          </TableRow>
        </TableHead>
        <TableBody>
          {rows.map((r) => {
            const name = txt(r.banner, 'title');
            const priority = typeof r.banner.values.priority === 'number' ? r.banner.values.priority : 0;
            const id = txt(r.banner, 'trackingId');
            return (
              <TableRow key={r.banner.id} hover>
                <TableCell sx={{ whiteSpace: 'nowrap' }}>
                  <IconButton size="small" aria-label={`Move ${name} up`} disabled={priority >= PRIORITY_MOST} onClick={() => void move(r, 1)}>↑</IconButton>
                  {priority}
                  <IconButton size="small" aria-label={`Move ${name} down`} disabled={priority <= 0} onClick={() => void move(r, -1)}>↓</IconButton>
                </TableCell>
                <TableCell sx={{ whiteSpace: 'nowrap' }}>
                  <Typography component="span" variant="body2" sx={{ fontFamily: 'monospace' }}>{id}</Typography>
                  <IconButton size="small" aria-label={`Copy the tracking id of ${name}`} onClick={() => copy(id)}><ContentCopy fontSize="inherit" /></IconButton>
                </TableCell>
                <TableCell sx={{ minWidth: 200 }}>
                  <Typography variant="body2" sx={{ fontWeight: 600 }}>{name} <StatusChip label={r.kind === 'strip' ? 'Top strip' : 'Page banner'} tone="info" /></Typography>
                  <Typography variant="caption" color="text.secondary">{txt(r.banner, 'text') || txt(r.banner, 'heading') || txt(r.banner, 'imageAlt')}</Typography>
                </TableCell>
                <TableCell>{r.sites.length ? r.sites.join(', ') : 'Every site'}</TableCell>
                <TableCell><Switch checked={r.banner.values.active === true} onChange={(e) => void toggle(r, e.target.checked)} slotProps={{ input: { 'aria-label': `${name} is on` } }} /></TableCell>
                <TableCell align="right">{r.figures.impressions}</TableCell>
                <TableCell align="right">{r.figures.clicks}</TableCell>
                <TableCell align="right">{r.figures.linkClicks}</TableCell>
                <TableCell align="right">{r.kind === 'strip' ? r.figures.termsClicks : '–'}</TableCell>
                <TableCell align="right">{r.figures.closes}</TableCell>
                <TableCell align="right">{percent(r.figures.ctr)}</TableCell>
              </TableRow>
            );
          })}
        </TableBody>
      </Table>
    </TableContainer>
  );
}
