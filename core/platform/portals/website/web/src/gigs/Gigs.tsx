/** Gigs: the numbers, every post with what the team does with it, and who is interested in one. */
import { DataTable, Empty, FormDialog, FormText, KeyValues, type DataColumn, request, SectionHeader, sectionPath, Stat, StatusChip, useApi, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import ButtonBase from '@mui/material/ButtonBase';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { post, siteApi, txt } from '../api.ts';
import { Choice, CopyField, day, Loaded, many, type MenuAction, Nothing, RowMenu, strings, useAct, useParam, useSite } from '../common.tsx';
import { GigEditor } from './GigEditor.tsx';
import { GIG_STATUS, needed, NOTE, pay, where, workDays, type GigList, type GigNumbers, type GigRow, type Interest } from './model.ts';
import { ContactDialog, Panel, PersonCard, Prose, type Whose } from './parts.tsx';

type Status = keyof typeof GIG_STATUS;
const STATUSES = Object.entries(GIG_STATUS).map(([value, [label]]) => [value, label] as const);
const statusOf = (r: GigRow) => txt(r.gig, 'status') as Status;
const titleOf = (r: GigRow) => txt(r.gig, 'title');
const cityOf = (r: GigRow) => txt(r.gig, 'city');
const posterOf = (r: GigRow) => txt(r.gig, 'poster') || 'The team';

function Standing({ row }: Readonly<{ row: GigRow }>) {
  const [label, tone] = GIG_STATUS[statusOf(row)];
  return row.over && statusOf(row) === 'open' ? <StatusChip label="Over" tone="warn" /> : <StatusChip label={label} tone={tone} />;
}

export function Gigs({ title }: Readonly<{ title: string }>) {
  const { org } = useSite();
  const [edit, setEdit] = useParam('edit');
  const state = useApi<GigList>(siteApi(org, 'gigs'));
  const none = state.data?.setup.categories.length === 0;
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Short work for freelancers. Open gigs are on your public board until they are closed or over."
        actions={<Button variant="contained" onClick={() => setEdit('new')} disabled={!state.data || none}>New gig</Button>} />
      <Loaded state={state}>
        {(data) => (
          <>
            <Numbers numbers={data.numbers} />
            {none && <Alert severity="info" action={<Button color="inherit" component={RouterLink} to={sectionPath(org, 'gig-settings')}>Gig settings</Button>}>Add the kinds of work you need first.</Alert>}
            {data.setup.open && <CopyField label="Board link" value={data.boardUrl} help="Share it: freelancers see the open gigs and join there" />}
            {data.rows.length === 0 ? <Nothing>No gigs yet.</Nothing> : <List data={data} onEdit={setEdit} onChanged={state.reload} />}
            {edit && !none && <GigEditor key={edit} gig={data.rows.find((r) => r.gig.id === edit)?.gig ?? null} categories={data.setup.categories} onClose={() => setEdit(null)} onSaved={() => { setEdit(null); state.reload(); }} />}
          </>
        )}
      </Loaded>
    </Stack>
  );
}

/** The numbers; each opens the list it counts. */
function Numbers({ numbers: n }: Readonly<{ numbers: GigNumbers }>) {
  const { org } = useSite();
  const tiles: Array<[string, number, string | null]> = [
    ['Open gigs', n.open, '?status=open'], ['To review', n.review, '?status=review'], ['Closed', n.closed, '?status=closed'], ['All gigs', n.total, '?'],
    ['Interests', n.interests, null], ['Freelancers', n.freelancers, sectionPath(org, 'freelancers')], ['People who posted', n.posters, null], ['Categories', n.categories, sectionPath(org, 'gig-settings')],
  ];
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: { xs: 'repeat(2, minmax(0, 1fr))', md: 'repeat(4, minmax(0, 1fr))' }, gap: 1 }}>
      {tiles.map(([label, value, to]) => {
        const tile = <Stat key={label} label={label} value={value} />;
        return to ? <ButtonBase key={label} component={RouterLink} to={to} sx={{ display: 'block', borderRadius: 1, textAlign: 'start' }}>{tile}</ButtonBase> : tile;
      })}
    </Box>
  );
}

function List({ data, onEdit, onChanged }: Readonly<{ data: GigList; onEdit: (id: string) => void; onChanged: () => void }>) {
  const { org } = useSite();
  const act = useAct();
  const [status, setStatus] = useParam('status');
  const [open, setOpen] = useParam('gig');
  const [category, setCategory] = useState('');
  const [city, setCity] = useState('');
  const [refused, setRefused] = useState<GigRow | null>(null);
  const { rows, setup } = data;
  const cities = [...new Set(rows.map(cityOf))].sort((a, b) => a.localeCompare(b));
  const shown = rows.filter((r) => (!status || statusOf(r) === status) && (!category || txt(r.gig, 'category') === category) && (!city || cityOf(r) === city));
  const move = async (r: GigRow, to: Status, done: string) => {
    if (await act(() => post(org, `gigs/${r.gig.id}/status`, { status: to }), { done })) onChanged();
  };
  const remove = async (r: GigRow) => {
    const kept = r.interests ? ` ${many(r.interests, 'person', 'people')} showed interest; that goes too.` : '';
    const ask = { title: `Delete ${titleOf(r)}?`, message: `It leaves the board for good.${kept}`, confirmLabel: 'Delete', destructive: true };
    if (await act(() => request(siteApi(org, `gigs/${r.gig.id}`), { method: 'DELETE' }), { ask, done: `${titleOf(r)} is deleted` })) onChanged();
  };
  const actions = (r: GigRow): MenuAction[] => {
    const moves: Record<Status, MenuAction[]> = {
      open: [{ label: 'Close', onClick: () => void move(r, 'closed', 'The gig is closed') }],
      closed: [{ label: 'Open again', onClick: () => void move(r, 'open', 'The gig is open again') }],
      review: [{ label: 'Accept', onClick: () => void move(r, 'open', 'The gig is on the board') }, { label: 'Do not accept', onClick: () => setRefused(r) }],
      rejected: [{ label: 'Accept', onClick: () => void move(r, 'open', 'The gig is on the board') }],
    };
    return [
      { label: 'See who is interested', onClick: () => setOpen(r.gig.id) }, { label: 'Edit', onClick: () => onEdit(r.gig.id) }, ...moves[statusOf(r)],
      { label: 'Delete', onClick: () => void remove(r), danger: true },
    ];
  };
  const columns: DataColumn<GigRow>[] = [
    {
      field: 'title', header: 'Gig', hideable: false, value: titleOf, render: (r) => (
        <Box sx={{ minWidth: 0 }}>
          <Typography variant="body2" sx={{ fontWeight: 600 }}>{titleOf(r)}</Typography>
          <Typography variant="caption" color="text.secondary">{[r.categoryName, ...strings(r.gig.values.roles)].join(' · ')}</Typography>
        </Box>
      ),
    },
    { field: 'status', header: 'Status', value: (r) => GIG_STATUS[statusOf(r)][0], render: (r) => <Standing row={r} /> },
    { field: 'where', header: 'Where', value: (r) => where(r.gig.values) },
    { field: 'when', header: 'When', value: (r) => txt(r.gig, 'workStart'), render: (r) => workDays(r.gig.values) || 'To agree' },
    { field: 'budget', header: 'Budget', type: 'number', align: 'right', value: (r) => r.gig.values.budget, render: (r) => pay(r.gig.values) || 'To agree' },
    { field: 'interests', header: 'Interested', type: 'number', align: 'right', value: (r) => r.interests },
    { field: 'poster', header: 'Posted by', value: posterOf },
    { field: 'createdAt', header: 'Posted', value: (r) => r.gig.createdAt, render: (r) => day(r.gig.createdAt) },
    { field: 'actions', header: 'Actions', align: 'right', sortable: false, filterable: false, exportable: false, hideable: false, render: (r) => <RowMenu name={titleOf(r)} actions={actions(r)} /> },
  ];
  const opened = rows.find((r) => r.gig.id === open);
  return (
    <>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <div style={{ flex: '1 1 160px', maxWidth: 240 }}><Choice label="Status" value={status ?? ''} onChange={(v) => setStatus(v || null)} options={STATUSES} allowEmpty="All" /></div>
        <div style={{ flex: '1 1 160px', maxWidth: 240 }}><Choice label="Category" value={category} onChange={setCategory} options={setup.categories.map((c) => [c.id, c.name] as const)} allowEmpty="Every category" /></div>
        <div style={{ flex: '1 1 160px', maxWidth: 240 }}><Choice label="City" value={city} onChange={setCity} options={cities.map((c) => [c, c] as const)} allowEmpty="Every city" /></div>
      </Stack>
      <DataTable<GigRow> tableId="website-gigs" ariaLabel="Gigs" columns={columns} rows={shown} getRowId={(r) => r.gig.id} rowLabel={titleOf} onRowClick={(r) => setOpen(r.gig.id)}
        emptyText="No gig matches." searchPlaceholder="Search gigs" />
      {opened && <GigDialog row={opened} canReveal={data.canReveal} onClose={() => setOpen(null)} />}
      {refused && <Refuse row={refused} onClose={() => setRefused(null)} onDone={() => { setRefused(null); onChanged(); }} />}
    </>
  );
}

function Refuse({ row, onClose, onDone }: Readonly<{ row: GigRow; onClose: () => void; onDone: () => void }>) {
  const { org } = useSite();
  const form = useSchemaForm(NOTE, {
    defaultValues: { note: '' },
    onSubmit: async ({ note }) => {
      await post(org, `gigs/${row.gig.id}/status`, { status: 'rejected', note });
      onDone();
    },
  });
  return (
    <FormDialog title={`Do not accept ${titleOf(row)}`} description="The partner reads your note and may change the gig." submitLabel="Do not accept" danger form={form} onClose={onClose}>
      <FormText name="note" label="Why?" required autoFocus multiline minRows={3} />
    </FormDialog>
  );
}

/** One gig with the people who are interested in it. */
function GigDialog({ row, canReveal, onClose }: Readonly<{ row: GigRow; canReveal: boolean; onClose: () => void }>) {
  const { org } = useSite();
  const [whose, setWhose] = useState<Whose | null>(null);
  const { gig } = row;
  const note = txt(gig, 'reviewNote');
  const state = useApi<{ items: Interest[] }>(siteApi(org, `gigs/${gig.id}/interests`));
  return (
    <>
      <Panel title={titleOf(row)} width="md" onClose={onClose}>
        <Stack spacing={2}>
          <KeyValues items={[
            ['Status', <Standing key="s" row={row} />], ['Category', row.categoryName], ['Roles', strings(gig.values.roles).join(', ')], ['Where', where(gig.values)],
            ['When', workDays(gig.values)], ['Budget', pay(gig.values)], ['Needed', needed(gig.values)], ['Posted by', posterOf(row)],
          ]} />
          {note && <Alert severity="warning">Not accepted: {note}</Alert>}
          <Prose>{txt(gig, 'description')}</Prose>
          {canReveal && txt(gig, 'postedBy') === 'partner' && <Button variant="outlined" color="inherit" sx={{ alignSelf: 'flex-start' }} onClick={() => setWhose({ gig: gig.id, name: posterOf(row) })}>Contact the partner</Button>}
          <Typography variant="h2" component="h3">Interested people</Typography>
          <Loaded state={state}>
            {({ items }) => (items.length === 0 ? <Empty>Nobody yet. Freelancers show interest with one tap on the board.</Empty> : (
              <Stack spacing={1.5}>
                {items.map((p) => (
                  <PersonCard key={p.id} person={p} note={`Interested since ${day(p.at)}`}
                    actions={canReveal && <Button variant="outlined" color="inherit" onClick={() => setWhose({ freelancer: p.freelancer, gig: gig.id, name: p.name })} aria-label={`Show the contact of ${p.name}`}>Show contact</Button>}>
                    {p.message && <Alert severity="info" icon={false}><Prose>{p.message}</Prose></Alert>}
                  </PersonCard>
                ))}
              </Stack>
            ))}
          </Loaded>
        </Stack>
      </Panel>
      {whose && <ContactDialog whose={whose} onClose={() => setWhose(null)} />}
    </>
  );
}
