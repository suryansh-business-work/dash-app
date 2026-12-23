import { Card, FormDialog, FormNumber, FormSwitch, notifySuccess, request, ScrollBox, SectionHeader, useApi, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { analyticsApi, type Board, type Window } from './api.ts';
import { PeriodBar, usePeriod } from './Period.tsx';
import { BoardView, Loaded } from './Shared.tsx';

export type OwnSettings = { count: boolean; replay: boolean; replayDays: number };
type Clicked = { portal: string; page: string; label: string; clicks: number };
type UseAnswer = { window: Window; board: Board; clicks: Clicked[]; settings: OwnSettings; all: boolean };

const DAYS = 'Keep replays 1 to 90 days';
const schema = y.object({
  count: y.boolean().defined(),
  replay: y.boolean().defined(),
  replayDays: y.number().typeError(DAYS).integer(DAYS).min(1, DAYS).max(90, DAYS).required(DAYS),
});

function SettingsDialog({ settings, onClose, onSaved }: Readonly<{ settings: OwnSettings; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(schema, {
    defaultValues: settings,
    onSubmit: async (values) => {
      await request(analyticsApi(org.slug, 'dashapp-use/settings'), { method: 'PUT', body: values });
      notifySuccess(values.replay ? 'Saved. New visits are kept as replays.' : 'Saved.');
      onClose();
      onSaved();
    },
  });
  return (
    <FormDialog title="What is kept of the use of DashApp" submitLabel="Save" maxWidth="xs" form={form} onClose={onClose}>
      <FormSwitch name="count" label="Count pages and clicks" hint="People are counted as hashes, never named." />
      <FormSwitch name="replay" label="Keep visits as replays" hint="Switching this off deletes every replay that is kept." />
      <FormNumber name="replayDays" label="Days a replay is kept" required />
    </FormDialog>
  );
}

/** How the organization's people use DashApp's own portals: pages, clicks, portals, and whether replays are kept. */
export function DashAppUse({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const { period, setPeriod, query } = usePeriod();
  const [all, setAll] = useState(false);
  const [editing, setEditing] = useState(false);
  const state = useApi<UseAnswer>(`${analyticsApi(org.slug, 'dashapp-use')}?${query}${all ? '&all=true' : ''}`);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="How the people of your organization use the portals of DashApp itself: who opened pages, which ones, and what they clicked. Nobody is named. Only owners and admins see it."
        actions={(
          <>
            <PeriodBar value={period} onChange={setPeriod} compares />
            {session.user.admin && <FormControlLabel control={<Switch checked={all} onChange={(_, on) => setAll(on)} />} label="Every organization" />}
            <Button color="inherit" sx={{ minHeight: 44 }} onClick={() => setEditing(true)}>Settings</Button>
          </>
        )}
      />
      <Loaded state={state}>
        {(d) => (
          <Stack spacing={2}>
            {!d.settings.count && <Typography variant="body2" color="text.secondary">Counting is off: nothing new is counted until it is switched on in Settings.</Typography>}
            <BoardView board={d.board} compare={d.window.compare} />
            <Card title="Most clicked">
              {d.clicks.length === 0 ? <Typography variant="body2" color="text.secondary">Nothing was clicked in this period.</Typography> : (
                <ScrollBox label="Most clicked">
                  <Table size="small" aria-label="Most clicked">
                    <TableHead><TableRow><TableCell>Element</TableCell><TableCell>Portal</TableCell><TableCell>Page</TableCell><TableCell align="right">Clicks</TableCell></TableRow></TableHead>
                    <TableBody>
                      {d.clicks.map((c) => (
                        <TableRow key={`${c.portal}${c.page}${c.label}`}><TableCell>{c.label}</TableCell><TableCell>{c.portal}</TableCell><TableCell>{c.page}</TableCell><TableCell align="right">{c.clicks}</TableCell></TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </ScrollBox>
              )}
            </Card>
            {editing && <SettingsDialog settings={d.settings} onClose={() => setEditing(false)} onSaved={state.reload} />}
          </Stack>
        )}
      </Loaded>
    </Stack>
  );
}
