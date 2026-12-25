/**
 * Portal modes: closing one of dashapp's own portals for planned work, or before it opens, with the words people read
 * there and the hours it lasts. For dashapp's platform admins.
 */
import { Card, formatDateTime, FormDateTime, FormSelect, FormText, SectionHeader, usePortal, useSchemaForm, FormDrawer, FormProblem, FormScope, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { modesPath, saveMode, type Line, type PortalMode } from './api.ts';
import { History, instant, Loaded, localInput, Rows, Status } from './common.tsx';
import { modeSchema } from './schemas.ts';

const MODES = [{ value: 'live', label: 'Open' }, { value: 'maintenance', label: 'Closed for planned work' }, { value: 'coming-soon', label: 'Not open yet (coming soon)' }];

const state = (p: PortalMode) => {
  if (p.mode === 'live') return <Status value="live" />;
  return p.now ? <Status value={p.mode} /> : <Status value={p.startsAt && new Date(p.startsAt) > new Date() ? 'scheduled' : 'over'} />;
};

const hours = (p: PortalMode) =>
  (p.mode === 'live' ? '—' : `${p.startsAt ? `From ${formatDateTime(p.startsAt)}` : 'From now on'}${p.endsAt ? ` to ${formatDateTime(p.endsAt)}` : ', until it is opened again'}`);

export function PortalModes({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const [picked, setPicked] = useState<PortalMode | null>(null);
  return (
    <Stack spacing={2}>
      <SectionHeader title={title} description="Close one portal for planned work, for everybody in every organization, and say when it is back. This portal cannot be closed." />
      {session.user.admin ? (
        <Loaded<{ items: PortalMode[]; history: Line[] }> path={modesPath(org.slug)}>
          {({ items, history }, reload) => (
            <>
              <Alert severity="info">Tech keeps the plan and tells every portal at once. A portal shows its closed page as soon as it runs a version that listens to this; Portal health says which ones do.</Alert>
              <Card title="Portals">
                <Rows
                  label="Portal modes" head={['Portal', 'Now', 'When', 'Message', 'Change']} empty="No portal is set up."
                  rows={items.map((p) => ({
                    key: p.portal,
                    cells: [
                      p.name, state(p), hours(p), p.message || '—',
                      <Button key="c" color="inherit" aria-label={`Change ${p.name}`} onClick={() => setPicked(p)}>Change</Button>,
                    ],
                  }))}
                />
              </Card>
              <Card title="History"><History lines={history} empty="No portal was ever closed." /></Card>
              {picked && <ModeDialog portal={picked} onClose={() => setPicked(null)} onDone={() => { setPicked(null); reload(); }} />}
            </>
          )}
        </Loaded>
      ) : <Alert severity="info">Only dashapp platform admins close a portal.</Alert>}
    </Stack>
  );
}

function ModeDialog({ portal: p, onClose, onDone }: Readonly<{ portal: PortalMode; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(modeSchema, {
    defaultValues: { mode: p.mode, message: p.message, startsAt: localInput(p.startsAt), endsAt: localInput(p.endsAt) },
    onSubmit: async ({ startsAt, endsAt, ...said }) => {
      await saveMode(org.slug, p.portal, { ...said, startsAt: instant(startsAt), endsAt: instant(endsAt) });
      onDone();
    },
  });
  const closes = form.watch('mode') !== 'live';
  return (
    <FormScope value={form}>
      <FormDrawer
        title={p.name} onClose={onClose} onSubmit={(event) => void form.submit(event)} busy={form.busy} changed={form.changed}
        actions={<Button type="submit" variant="contained" color={closes ? 'error' : 'inherit'} disabled={form.busy}>{form.busy ? t('Saving…') : t('Save')}</Button>}
      >
        <Stack spacing={2.5}>
          <FormSelect name="mode" label="The portal is" options={MODES} />
          {closes && (
            <>
              <FormText name="message" label="Message" hint="What people read there: what you do and when it is back." multiline minRows={3} />
              <FormDateTime name="startsAt" label="Closes at" hint="Empty closes it as soon as you save." />
              <FormDateTime name="endsAt" label="Opens again at" hint="Empty keeps it closed until somebody opens it here." />
              <Typography variant="caption" color="text.secondary">Both times are on your own clock.</Typography>
            </>
          )}
          <FormProblem problem={form.problem} />
        </Stack>
      </FormDrawer>
    </FormScope>
  );
}
