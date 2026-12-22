/** One run: what it did step by step, what it asked other services, what its AI cost, and a way to stop it or try it again. */
import { canManage, DetailDrawer, formatDateTime, KeyValues, PanelSection, useApi, useConfirm, usePortal } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { cancelRun, retryRun, runPath, type RunDetail } from './api.ts';
import { Loading, Problem, Status, useRun } from './common.tsx';

const money = (usd: number) => `$${usd.toFixed(usd < 0.01 ? 4 : 2)}`;

export function RunDrawer({ id, onClose, onChanged }: Readonly<{ id: string; onClose: () => void; onChanged: () => void }>) {
  const { org, session } = usePortal();
  const info = useApi<RunDetail>(runPath(org.slug, id));
  const confirm = useConfirm();
  const [busy, run] = useRun();
  const r = info.data;
  if (!r) return <DetailDrawer open onClose={onClose} title="Run">{info.error ? <Problem error={info.error} retry={info.reload} /> : <Loading />}</DetailDrawer>;
  const manager = canManage(session, org);
  const stop = async () => {
    if (!(await confirm({ title: 'Stop this run?', message: 'It stops after the step it is in. What it already did stays done.', confirmLabel: 'Stop it', destructive: true }))) return;
    await run(() => cancelRun(org.slug, id), 'The run is asked to stop.');
    info.reload();
    onChanged();
  };
  const again = async () => {
    await run(() => retryRun(org.slug, id), 'Tried again. The new run is in the list.');
    info.reload();
    onChanged();
  };
  const footer = manager && (r.canCancel || r.canRetry) && (
    <Stack direction="row" sx={{ gap: 1 }}>
      {r.canCancel && <Button color="error" variant="outlined" disabled={busy || r.cancelRequested} onClick={() => void stop()}>{r.cancelRequested ? 'Stopping…' : 'Stop this run'}</Button>}
      {r.canRetry && <Button variant="contained" disabled={busy} onClick={() => void again()}>Try again</Button>}
    </Stack>
  );
  return (
    <DetailDrawer open onClose={onClose} title={r.name} subtitle={r.agentName || undefined} footer={footer || undefined}>
      <PanelSection title="About it">
        <KeyValues
          items={[
            ['Status', <Status key="s" value={r.status} />], ['Started', formatDateTime(r.startedAt)], ['Started by', r.by || (r.trigger === 'schedule' ? 'On schedule' : null)],
            ['Took', r.seconds === null ? null : `${r.seconds}s`], ['Tried again', r.retries ? `${r.retries} time${r.retries === 1 ? '' : 's'}` : null], ['Error', r.error || null],
          ]}
        />
      </PanelSection>
      <PanelSection title="Steps">
        <Stack component="ul" spacing={0.5} sx={{ m: 0, pl: 2 }}>
          {r.steps.map((s, i) => (
            <Typography component="li" key={`${r.id}-${i}`} variant="body2" color={s.ok ? 'text.primary' : 'error'}>{s.label}: {s.detail}</Typography>
          ))}
        </Stack>
      </PanelSection>
      <PanelSection title="What the AI cost">
        <Typography variant="body2">
          {r.ai.calls === 0 ? 'The AI was not used.' : `${r.ai.calls} AI ${r.ai.calls === 1 ? 'call' : 'calls'}, ${r.ai.tokens} tokens, ${money(r.ai.usd)}${r.ai.unpriced ? ` (${r.ai.unpriced} without a price)` : ''}.`}
        </Typography>
      </PanelSection>
      <PanelSection title="Calls to other services">
        {r.calls.length === 0 && <Typography variant="body2">None.</Typography>}
        <Stack component="ul" spacing={0.5} sx={{ m: 0, pl: 2 }}>
          {r.calls.map((c, i) => (
            <Typography component="li" key={`${c.at}-${i}`} variant="body2" color={c.ok ? 'text.primary' : 'error'}>
              {c.service}: {c.what} · {c.ms} ms{c.ok ? '' : ` · ${c.error || 'failed'}`}
            </Typography>
          ))}
        </Stack>
      </PanelSection>
    </DetailDrawer>
  );
}
