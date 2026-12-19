/** The public pages of contests at `/c/<org>`: the list, one contest and the public leaderboards. Nobody signs in. */
import { ColorModeProvider, ThemeToggle, useApi } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import { BrowserRouter, Link as RouterLink, Route, Routes, useParams } from 'react-router-dom';
import { Empty, Loading, plural, Problem, Status } from '../../common.tsx';
import { KINDS } from '../api.ts';
import { datesText } from '../ContestPage.tsx';
import { listPath, publicBoardPath, type PublicBoard, type PublicContest, type PublicList } from './api.ts';
import { Block, Places, Result, Rewards } from './parts.tsx';
import { PlayPage } from './PlayPage.tsx';

/** The organization of a `/c/<org>…` address, or null. */
export const contestOrg = (pathname: string): string | null => /^\/c\/([a-z0-9-]+)(\/|$)/.exec(pathname)?.[1] ?? null;

const back = <Box><Link component={RouterLink} to="/" sx={{ display: 'inline-flex', alignItems: 'center', minHeight: 44 }}>All contests</Link></Box>;
const heading = (title: string, about: ReactNode) => (
  <Box>
    <Typography variant="h4" component="h1" sx={{ overflowWrap: 'anywhere' }}>{title}</Typography>
    <Typography color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{about}</Typography>
  </Box>
);

function ListPage({ org }: Readonly<{ org: string }>) {
  const page = useApi<PublicList>(listPath(org));
  const d = page.data;
  if (!d) return page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />;
  const open = (c: PublicContest) => c.state !== 'ended';
  const group = (title: string, items: PublicContest[]) => items.length > 0 && (
    <Block title={title}>
      {items.map((c) => (
        <Stack key={c.id} direction="row" spacing={1} useFlexGap sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
          <Box sx={{ flexGrow: 1, minWidth: 200 }}>
            <Link component={RouterLink} to={`/${c.id}`} sx={{ display: 'inline-flex', alignItems: 'center', minHeight: 44, fontWeight: 650, overflowWrap: 'anywhere' }}>{c.name}</Link>
            <Typography variant="body2" color="text.secondary">{KINDS[c.kind]}. {datesText({ startsAt: c.startsAt ?? '', endsAt: c.endsAt ?? '' })}</Typography>
          </Box>
          <Status value={c.state} />
        </Stack>
      ))}
    </Block>
  );
  return (
    <>
      {heading(d.org, 'Contests and leaderboards')}
      {d.items.length + d.boards.length === 0 && <Empty>There is nothing to take part in right now.</Empty>}
      {group('Take part', d.items.filter(open))}
      {d.boards.length > 0 && (
        <Block title="Leaderboards">
          {d.boards.map((b) => (
            <Box key={b.id}>
              <Link component={RouterLink} to={`/board/${b.id}`} sx={{ display: 'inline-flex', alignItems: 'center', minHeight: 44 }}>{b.name}</Link>
              {b.about && <Typography variant="body2" color="text.secondary">{b.about}</Typography>}
            </Box>
          ))}
        </Block>
      )}
      {group('Over', d.items.filter((c) => !open(c)))}
    </>
  );
}

function BoardPage({ org }: Readonly<{ org: string }>) {
  const { board = '' } = useParams();
  const [period, setPeriod] = useState('month');
  const page = useApi<PublicBoard>(publicBoardPath(org, board, period));
  const d = page.data;
  if (!d) return <>{back}{page.error ? <Problem error={page.error} retry={page.reload} /> : <Loading />}</>;
  return (
    <>
      {back}
      {heading(d.board.name, d.board.about || d.org)}
      <TextField select label="Period" value={period} onChange={(e) => setPeriod(e.target.value)} sx={{ maxWidth: 240 }}>
        <MenuItem value="month">This month</MenuItem>
        <MenuItem value="year">This year</MenuItem>
        <MenuItem value="all">All time</MenuItem>
      </TextField>
      {d.published && <Result result={d.published} />}
      <Block title="The best places">
        {d.rows.length === 0 ? <Empty>Nobody has points in this period yet.</Empty> : <Places rows={d.rows} />}
        <Typography variant="body2" color="text.secondary">{plural(d.people, 'person has', 'people have')} points. With equal points, who had them first is in front.</Typography>
      </Block>
      <Rewards rewards={d.rewards} />
      {d.earns.length > 0 && (
        <Block title="How to get points">
          {d.earns.map((e) => <Typography key={e.name}>{e.name}: {plural(e.points, 'point', 'points')}{e.per > 0 && ` for every ${e.per} spent`}</Typography>)}
        </Block>
      )}
    </>
  );
}

function OnePage({ org }: Readonly<{ org: string }>) {
  const { id = '' } = useParams();
  return <>{back}<PlayPage key={id} org={org} id={id} /></>;
}

export function ContestApp({ org }: Readonly<{ org: string }>) {
  return (
    <ColorModeProvider>
      <BrowserRouter basename={`/c/${org}`}>
        <Box sx={{ minHeight: '100vh', bgcolor: 'background.default', color: 'text.primary', px: 2, py: { xs: 1, sm: 4 }, '& .MuiButton-root': { minHeight: 44 } }}>
          <Stack component="main" spacing={2.5} sx={{ maxWidth: 720, mx: 'auto' }}>
            <Box sx={{ display: 'flex', justifyContent: 'flex-end' }}><ThemeToggle /></Box>
            <Routes>
              <Route path="/" element={<ListPage org={org} />} />
              <Route path="/board/:board" element={<BoardPage org={org} />} />
              <Route path="/:id" element={<OnePage org={org} />} />
              <Route path="*" element={<>{back}<Empty>There is nothing at this address.</Empty></>} />
            </Routes>
          </Stack>
        </Box>
      </BrowserRouter>
    </ColorModeProvider>
  );
}
