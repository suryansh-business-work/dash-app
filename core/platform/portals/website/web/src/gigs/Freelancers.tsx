/** The freelancer directory: search and filters, without contacts; opening one asks why and is written down. */
import { Empty, request, SectionHeader, useApi, useDebounced, withQuery } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { post, siteApi } from '../api.ts';
import { Choice, day, Loaded, many, Nothing, RowMenu, Toggle, useAct, useSite } from '../common.tsx';
import type { ContactView, Directory, Freelancer } from './model.ts';
import { ContactDialog, Panel, PersonCard, type Whose } from './parts.tsx';

const ANY = { q: '', category: '', city: '', available: '' };

export function Freelancers({ title }: Readonly<{ title: string }>) {
  const { org, admin } = useSite();
  const act = useAct();
  const [filters, setFilters] = useState(ANY);
  const [page, setPage] = useState(1);
  const [whose, setWhose] = useState<Whose | null>(null);
  const [log, setLog] = useState(false);
  const used = Object.entries(useDebounced(filters)).filter(([, value]) => value.trim());
  const query = new URLSearchParams([...used, ['page', String(page)]]);
  const state = useApi<Directory>(withQuery(siteApi(org, 'freelancers'), query.toString()));
  const set = (next: Partial<typeof ANY>) => { setFilters({ ...filters, ...next }); setPage(1); };
  const block = async (p: Freelancer) => {
    const ask = p.blocked ? undefined : { title: `Block ${p.name}?`, message: 'They leave every gig and their link stops. They are not told.', confirmLabel: 'Block', destructive: true };
    if (await act(() => post(org, `freelancers/${p.freelancer}/block`, { blocked: !p.blocked }), { ask, done: p.blocked ? `${p.name} is back` : `${p.name} is blocked` })) state.reload();
  };
  const remove = async (p: Freelancer) => {
    const ask = { title: `Delete the profile of ${p.name}?`, message: 'The profile and every interest of theirs are deleted for good. They may join again.', confirmLabel: 'Delete', destructive: true };
    if (await act(() => request(siteApi(org, `freelancers/${p.freelancer}`), { method: 'DELETE' }), { ask, done: `The profile of ${p.name} is deleted` })) state.reload();
  };
  const { categories = [], cities = [] } = state.data ?? {};
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="People who joined on your gig board. Phone numbers and emails stay hidden until someone who may opens one, with a reason."
        actions={admin && <Button variant="outlined" color="inherit" onClick={() => setLog(true)}>Who looked at contacts</Button>} />
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
        <TextField label="Search" placeholder="Name, skill or words of the profile" size="small" value={filters.q} onChange={(e) => set({ q: e.target.value })} sx={{ flex: '2 1 220px', maxWidth: 360 }} />
        <div style={{ flex: '1 1 160px', maxWidth: 240 }}><Choice label="Category" value={filters.category} onChange={(category) => set({ category })} options={categories.map((c) => [c.id, c.name] as const)} allowEmpty="Every category" /></div>
        <div style={{ flex: '1 1 160px', maxWidth: 240 }}><Choice label="City" value={filters.city} onChange={(city) => set({ city })} options={cities.map((c) => [c, c] as const)} allowEmpty="Every city" /></div>
        <Toggle label="Takes work now" checked={Boolean(filters.available)} onChange={(on) => set({ available: on ? 'true' : '' })} />
      </Stack>
      <Loaded state={state}>
        {(data) => (data.items.length === 0 ? <Nothing>{used.length ? 'Nobody matches these filters.' : 'Nobody joined yet. Share the link of your gig board.'}</Nothing> : (
          <>
            <Typography variant="body2" color="text.secondary" role="status">{many(data.total, 'freelancer', 'freelancers')}</Typography>
            <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'minmax(0, 1fr)', lg: 'repeat(2, minmax(0, 1fr))' }, gap: 1.5 }}>
              {data.items.map((p) => (
                <PersonCard key={p.freelancer} person={p} note={`Joined ${day(p.joinedAt)} · interested in ${many(p.interests, 'gig', 'gigs')}`}
                  actions={(
                    <>
                      {data.canReveal && <Button variant="outlined" color="inherit" onClick={() => setWhose({ freelancer: p.freelancer, name: p.name })} aria-label={`Show the contact of ${p.name}`}>Show contact</Button>}
                      {data.canManage && <RowMenu name={p.name} actions={[{ label: p.blocked ? 'Let them back in' : 'Block', onClick: () => void block(p) }, { label: 'Delete the profile', onClick: () => void remove(p), danger: true }]} />}
                    </>
                  )} />
              ))}
            </Box>
            {data.total > data.pageSize && <Pagination count={Math.ceil(data.total / data.pageSize)} page={page} onChange={(_, next) => setPage(next)} sx={{ alignSelf: 'center' }} />}
          </>
        ))}
      </Loaded>
      {whose && <ContactDialog whose={whose} onClose={() => setWhose(null)} />}
      {log && <LogPanel onClose={() => setLog(false)} />}
    </Stack>
  );
}

/** Who looked at whose contact; the contact itself is not in it. */
function LogPanel({ onClose }: Readonly<{ onClose: () => void }>) {
  const { org } = useSite();
  const state = useApi<{ items: ContactView[] }>(siteApi(org, 'gig-contacts'));
  return (
    <Panel title="Who looked at contacts" width="md" onClose={onClose}>
      <Loaded state={state}>
        {({ items }) => (items.length === 0 ? <Empty>Nobody looked at a contact yet.</Empty> : (
          <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
            {items.map((v) => (
              <Box component="li" key={v.id} sx={{ overflowWrap: 'anywhere' }}>
                <Typography variant="body2">{v.by} looked at {v.name}{v.gigTitle && ` for ${v.gigTitle}`}</Typography>
                <Typography variant="body2" color="text.secondary">{day(v.at)} · {v.reason}</Typography>
              </Box>
            ))}
          </Stack>
        ))}
      </Loaded>
    </Panel>
  );
}
