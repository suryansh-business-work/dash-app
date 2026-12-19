import { type DataColumn, DataTable, FormCheckboxes, FormDialog, FormRadio, notifySuccess, request, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Typography from '@mui/material/Typography';
import { useMemo, useState } from 'react';
import { analyticsApi, type BoardReaders, type ReadersAnswer } from './api.ts';
import { Loaded } from './Shared.tsx';

const NAMES = new Intl.ListFormat('en', { type: 'conjunction' });

/** Who opens a dashboard nobody decided about. */
export function usualLine(b: BoardReaders): string {
  return b.portals.length ? `Owners, admins and who may open ${NAMES.format(b.portals)}` : 'Everybody in Analytics';
}

/** Who opens it now. */
export function readersLine(b: BoardReaders): string {
  switch (b.who) {
    case 'managers':
      return 'Owners and admins';
    case 'people':
      return `Owners, admins, ${NAMES.format(b.emails)}`;
    case 'team':
      return 'Everybody in Analytics';
    default:
      return usualLine(b);
  }
}

const schema = y.object({
  who: y.mixed<BoardReaders['who']>().defined(),
  emails: y.array(y.string().defined()).defined().when('who', { is: 'people', then: (s) => s.min(1, 'Choose who') }),
});

function ReadersDialog({ of, members, onClose, onSaved }: Readonly<{ of: BoardReaders; members: string[]; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: { who: of.who, emails: of.emails.filter((e) => members.includes(e)) },
    onSubmit: async (v) => {
      await request(analyticsApi(org.slug, `readers/${of.area}`), { method: 'PUT', body: { who: v.who, emails: v.who === 'people' ? v.emails : [] } });
      notifySuccess(`Saved who opens ${of.label}.`);
      onSaved();
      onClose();
    },
  });
  const named = form.watch('who') === 'people';
  return (
    <FormDialog title={`Who opens ${of.label}?`} form={form} onClose={onClose}>
      <FormRadio
        name="who" label="Who"
        options={[
          { value: 'usual', label: `As usual: ${usualLine(of)}` },
          { value: 'managers', label: 'Owners and admins only' },
          ...(members.length ? [{ value: 'people', label: 'Owners, admins and the members I choose' }] : []),
          { value: 'team', label: 'Everybody in Analytics' },
        ]}
      />
      {named && <FormCheckboxes name="emails" label="Members" row={false} options={members.map((value) => ({ value, label: value }))} />}
    </FormDialog>
  );
}

/** Who may open each ready dashboard, for owners and admins to decide. */
export function Readers() {
  const { org } = usePortal();
  const state = useApi<ReadersAnswer>(analyticsApi(org.slug, 'readers'));
  const [open, setOpen] = useState<BoardReaders | null>(null);
  const columns = useMemo<Array<DataColumn<BoardReaders>>>(() => [
    { field: 'label', header: 'Dashboard' },
    { field: 'who', header: 'Who opens it', value: readersLine, render: (b) => <>{readersLine(b)}{b.who !== 'usual' && <Typography variant="caption" component="div" color="text.secondary">{`Usually: ${usualLine(b)}`}</Typography>}</> },
    {
      field: 'do', header: '', sortable: false, filterable: false, hideable: false, exportable: false,
      render: (b) => <Button size="small" color="inherit" aria-label={`Change who opens ${b.label}`} onClick={() => setOpen(b)}>Change</Button>,
    },
  ], []);
  return (
    <Loaded state={state}>
      {(d) => (
        <>
          <Typography variant="body2" color="text.secondary" sx={{ mb: 1 }}>
            It counts for the page, its export, saved reports, insights, alerts and its figures on dashboards people build. A mail shows what whoever set it up chose. The lists of payments and costs under Revenue and Costs stay open to everybody in Analytics. Working time is always for owners and admins.
          </Typography>
          <DataTable tableId="analytics-readers" ariaLabel="Who opens the dashboards" columns={columns} rows={d.boards} getRowId={(b) => b.area} savedViews={false} exportFormats={[]} />
          {open && <ReadersDialog of={open} members={d.members} onClose={() => setOpen(null)} onSaved={state.reload} />}
        </>
      )}
    </Loaded>
  );
}
