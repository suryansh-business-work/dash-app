import { Card, Loading, Problem, request, StatusChip, useApi, type Tone } from '@dashapp/platform-ui';
import AutoAwesome from '@mui/icons-material/AutoAwesome';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { flowAt, type Flow, type Idea } from './api.ts';
import { useAct } from './common.tsx';

const IMPACT: Record<Idea['impact'], [string, Tone]> = { high: ['Helps a lot', 'good'], medium: ['Helps', 'info'], low: ['Helps a little', 'neutral'] };
const STATE: Record<string, (idea: Idea) => string> = {
  applied: (i) => `In version ${i.revision}. Make that version live to use it.`,
  dismissed: () => 'Put aside.',
  applying: () => 'It is being drawn.',
};

type Props = Readonly<{ flow: Flow; org: string; onSaved: (flow: Flow) => void }>;

/** What AI would change, from how the runs went. Applying one saves a new version; nothing goes live by itself. */
export function Ideas({ flow, org, onSaved }: Props) {
  const path = flowAt(org, flow.workflow.id, '/ideas');
  const { data, error, reload } = useApi<{ items: Idea[] }>(path);
  const { busy, act } = useAct();
  const ask = async () => {
    await act(() => request(path, { method: 'POST' }));
    reload();
  };
  const drop = async (id: string) => {
    await act(() => request(`${path}/${id}`, { method: 'DELETE' }), 'Put aside');
    reload();
  };
  const apply = async (id: string) => {
    const saved = await act(() => request<Flow>(`${path}/${id}`, { method: 'POST' }), 'Drawn into a new version');
    reload();
    if (saved) onSaved(saved);
  };
  const button = (label: string, name: string, onClick: () => unknown) => (
    <Button size="small" variant="outlined" color="inherit" disabled={busy} aria-label={name} onClick={() => void onClick()}>{label}</Button>
  );
  return (
    <Card
      title="What could be better"
      action={flow.may.edit && <Button size="small" color="inherit" startIcon={<AutoAwesome />} disabled={busy} onClick={() => void ask()}>{busy ? 'One moment…' : 'Ask AI for ideas'}</Button>}
    >
      {error && <Problem error={error} retry={reload} />}
      {!error && !data && <Loading />}
      {data?.items.length === 0 && <Typography variant="body2" color="text.secondary">No ideas yet. AI looks at the last 30 days of runs and says what to change.</Typography>}
      <Stack component="ul" spacing={1.5} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {data?.items.map((i) => (
          <Box component="li" key={i.id}>
            <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
              <Typography variant="body2" sx={{ fontWeight: 600 }}>{i.title}</Typography>
              <StatusChip label={IMPACT[i.impact][0]} tone={IMPACT[i.impact][1]} />
            </Stack>
            <Typography variant="body2" color="text.secondary">{i.detail}</Typography>
            {i.status === 'new' ? flow.may.edit && (
              <Stack direction="row" sx={{ gap: 1, mt: 0.5 }}>
                {button('Apply', `Apply: ${i.title}`, () => apply(i.id))}
                {button('Put aside', `Put aside: ${i.title}`, () => drop(i.id))}
              </Stack>
            ) : <Typography variant="caption">{STATE[i.status](i)}</Typography>}
          </Box>
        ))}
      </Stack>
    </Card>
  );
}
