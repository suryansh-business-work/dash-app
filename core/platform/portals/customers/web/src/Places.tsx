/** Places guests review, and which page on Google belongs to each. */
import { act, FormDialog, FormSelect, Line, Lines, moment, Page, send, UrlTabs, useApi, useConfirm, useDesk, useRecords, useSchemaForm, y, type PortalRecord } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import { useState } from 'react';
import type { GooglePlace } from './api.ts';
import { Everything } from './common.tsx';

type One = Readonly<{ place: PortalRecord; onDone: () => void }>;
export const connectSchema = y.object({ location: y.string().required('Choose the place at Google.') });

function Connect({ place, onDone, onClose }: One & { onClose: () => void }) {
  const { api } = useDesk('places');
  const { data, error } = useApi<{ locations: GooglePlace[] }>(api('google/places'));
  const form = useSchemaForm(connectSchema, {
    defaultValues: { location: '' },
    onSubmit: async (v) => {
      if (!await act(() => send('POST', api(`places/${place.id}/google`), v), 'Connected. Its reviews come in every hour.')) return;
      onDone();
      onClose();
    },
  });
  return (
    <FormDialog title={`Connect ${String(place.values.name)}`} submitLabel="Connect" form={form} onClose={onClose} disabled={!data?.locations.length}>
      {error && <Alert severity="info">{error.message} An owner connects Google Business Profile in the Integrations portal.</Alert>}
      {data?.locations.length === 0 && <Alert severity="info">The Google account that is connected has no places.</Alert>}
      <FormSelect name="location" label="Place at Google" required options={(data?.locations ?? []).map((l) => ({ value: l.location, label: [l.name, l.address].filter(Boolean).join(', ') }))} />
    </FormDialog>
  );
}

function Google() {
  const { api, boss } = useDesk('places');
  const confirm = useConfirm();
  const { items, reload } = useRecords('places');
  const [chosen, setChosen] = useState<PortalRecord | null>(null);
  const read = async (id: string) => { if (await act(() => send('POST', api(`places/${id}/read`)), 'The reviews are up to date.')) reload(); };
  const part = async ({ id, values }: PortalRecord) => {
    const sure = await confirm({ title: `Disconnect ${String(values.name)}?`, message: 'The reviews that are here stay. New ones no longer come in.', confirmLabel: 'Disconnect', destructive: true });
    if (sure && await act(() => send('POST', api(`places/${id}/google`), { location: '' }), 'Disconnected.')) reload();
  };
  return (
    <>
      <Lines title="Reviews on Google" empty="Add your places first, under All places.">
        {items.map((p) => {
          const v = p.values;
          const tied = Boolean(v.googleLocation);
          const about = tied ? [`Connected to ${String(v.googleName)}`, v.readAt && `read ${moment(String(v.readAt))}`, v.readProblem] : [v.googlePlace || v.reviewLink ? 'Guests are sent to Google. Its reviews are not read here.' : 'No Google page yet'];
          return (
            <Line
              key={p.id} main={String(v.name)} detail={about.filter(Boolean).join(' · ')}
              end={tied
                ? <><Button size="small" onClick={() => void read(p.id)}>Read now</Button>{boss && <Button size="small" color="inherit" onClick={() => void part(p)}>Disconnect</Button>}</>
                : boss && <Button size="small" variant="outlined" onClick={() => setChosen(p)}>Connect to Google</Button>}
            />
          );
        })}
      </Lines>
      {chosen && <Connect place={chosen} onDone={reload} onClose={() => setChosen(null)} />}
    </>
  );
}

export function Places({ title }: Readonly<{ title: string }>) {
  return (
    <Page title={title}>
      <UrlTabs label="Places" items={[{ value: 'all', label: 'All places', content: <Everything module="places" title="All places" /> }, { value: 'google', label: 'Google', content: <Google /> }]} />
    </Page>
  );
}
