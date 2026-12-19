import { Problem, request, useApi, useConfirm } from '@dashapp/platform-ui';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Typography from '@mui/material/Typography';
import { flowAt, type Catalog, type Step, type TrustList, type TrustRow } from './api.ts';
import { useAct, when } from './common.tsx';

/** Does this step ask a person before it acts? */
export function asksFirst(step: Step, catalog: Catalog): boolean {
  const { portal, records, message } = step.config;
  if (step.kind === 'change_record') return catalog.askFirst.includes(String(portal));
  const named = Array.isArray(records) ? records.map((r) => String(r).trim().toLowerCase().split('.')[0]) : [];
  return step.kind === 'agent' && (message === true || named.some((p) => catalog.askFirst.includes(p)));
}

function historyOf(row: TrustRow): string {
  if (!row.allowed && !row.refused) return 'Nobody was asked about it yet.';
  return `People allowed it ${row.allowed} times and refused it ${row.refused} times.`;
}

type Props = Readonly<{ org: string; flow: string; step: Step; dirty: boolean }>;

/** Lets an owner or admin trust a step, so it acts without asking each time. */
export function TrustSwitch({ org, flow, step, dirty }: Props) {
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const path = flowAt(org, flow, '/trust');
  const { data, error, reload } = useApi<TrustList>(path);
  if (error) return <Problem error={error} retry={reload} />;
  const row = data?.items.find((i) => i.node === step.id);
  const set = async (trusted: boolean) => {
    const ask = {
      title: 'Let it act without asking?',
      message: step.kind === 'agent'
        ? 'The AI then changes these records and messages people with nobody looking first. What it does can depend on texts from outside. Changing the step takes the trust back.'
        : 'It then changes the record every time, with the values earlier steps give it. Changing the step takes the trust back.',
      confirmLabel: 'Trust this step',
    };
    if (trusted && !(await confirm(ask))) return;
    await act(() => request(path, { method: 'PUT', body: { node: step.id, trusted, revision: data!.revision } }), trusted ? 'It acts without asking' : 'It asks first again');
    reload();
  };
  if (!data) return null;
  if (!row) return <Typography variant="body2" color="text.secondary">It asks an owner or admin before it acts. Save the drawing to trust it.</Typography>;
  return (
    <Stack spacing={0.5}>
      <FormControlLabel
        control={<Switch size="small" checked={row.trusted && !dirty} disabled={busy || dirty || !data.mayChange} onChange={(_, on) => void set(on)} />}
        label="Trust this step: act without asking"
      />
      {row.trusted && !dirty && <Typography variant="caption" color="text.secondary">{`Trusted by ${row.by} on ${when(row.at)}.`}</Typography>}
      {row.changed && <Typography variant="caption" color="text.secondary">{`${row.by} trusted it before it was changed, so it asks again.`}</Typography>}
      <Typography variant="caption" color="text.secondary">{historyOf(row)}</Typography>
      {dirty && <Typography variant="caption" color="text.secondary">Save the drawing first.</Typography>}
      {!data.mayChange && <Typography variant="caption" color="text.secondary">An owner or admin decides this.</Typography>}
    </Stack>
  );
}
