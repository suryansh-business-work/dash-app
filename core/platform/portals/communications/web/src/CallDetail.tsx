/**
 * One call in the side panel: the recording to play, the transcript as a chat (who said what, with a search), and
 * what happened during the call, step by step. While the call is going on the panel keeps itself up to date.
 */
import { formatDateTime, formatMoney, recordApi, StatusChip, useApi, usePolling, usePortal, type PortalRecord, type RecordPage } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { listPath, str } from './api.ts';
import { duration, Empty, ms, Problem, statusTone } from './common.tsx';
import { safeUrl } from './WhatsappBubble.tsx';

const LIVE = ['queued', 'initiated', 'ringing', 'in-progress'];
export const isLive = (r: PortalRecord) => LIVE.includes(str(r.values.status));

export type Line = { who: string; text: string; ours: boolean };
const OURS = /^(agent|ai|assistant|bot|caller|us|user \(agent\))$/i;

/** "Agent: Hello" lines as who said what; a line without a name goes on with the one before. */
export function transcriptLines(raw: string): Line[] {
  const out: Line[] = [];
  for (const line of raw.split('\n').map((l) => l.trim()).filter(Boolean)) {
    const m = /^([A-Za-z][\w ()'-]{0,30}):\s*(.+)$/.exec(line);
    const last = out.at(-1);
    if (m) out.push({ who: m[1]!, text: m[2]!, ours: OURS.test(m[1]!) });
    else if (last) last.text += `\n${line}`;
    else out.push({ who: '', text: line, ours: false });
  }
  return out;
}

function Transcript({ raw }: Readonly<{ raw: string }>) {
  const [q, setQ] = useState('');
  const lines = transcriptLines(raw);
  const found = lines.filter((l) => `${l.who} ${l.text}`.toLowerCase().includes(q.trim().toLowerCase()));
  return (
    <Stack spacing={1}>
      <TextField size="small" label="Search the transcript" value={q} onChange={(e) => setQ(e.target.value)} />
      {found.length === 0 && <Empty>Nobody said that.</Empty>}
      <Stack spacing={0.75} role="log" aria-label="Transcript" sx={{ maxHeight: 360, overflowY: 'auto' }}>
        {found.map((l, i) => (
          <Box key={i} sx={{ alignSelf: l.ours ? 'flex-end' : 'flex-start', maxWidth: '85%', px: 1.25, py: 0.75, borderRadius: 2, bgcolor: l.ours ? 'action.selected' : 'action.hover' }}>
            {l.who && <Typography variant="caption" color="text.secondary" component="div">{l.who}</Typography>}
            <Typography variant="body2" sx={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{l.text}</Typography>
          </Box>
        ))}
      </Stack>
    </Stack>
  );
}

export function CallDetail({ record }: Readonly<{ record: PortalRecord }>) {
  const { org } = usePortal();
  const fresh = useApi<PortalRecord>(recordApi(org.slug, 'calls', record.id));
  const events = useApi<RecordPage>(listPath(org.slug, 'call-events', { call: record.id }, 'createdAt'));
  const call = fresh.data ?? record;
  const live = isLive(call);
  usePolling(() => { fresh.reload(); events.reload(); }, { intervalMs: 5000, enabled: live });
  const v = call.values;
  const recording = safeUrl(str(v.recordingUrl));
  const transcript = str(v.transcript);
  const facts = [
    typeof v.durationSeconds === 'number' && `Lasted ${duration(v.durationSeconds)}`,
    typeof v.cost === 'number' && `Cost ${formatMoney(v.cost, str(v.costCurrency).toUpperCase() || undefined)}`,
  ].filter(Boolean).join(' · ');
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ gap: 1, alignItems: 'center' }}>
        <StatusChip label={str(v.status)} tone={statusTone('status', str(v.status)) ?? 'neutral'} />
        {live && <Typography variant="caption" color="text.secondary">Going on now; this updates by itself.</Typography>}
        {facts && <Typography variant="body2" color="text.secondary">{facts}</Typography>}
      </Stack>
      {str(v.error) && <Alert severity="error">{str(v.error)}</Alert>}
      {recording && <Box component="audio" controls preload="none" src={recording} aria-label="Recording" sx={{ width: '100%' }} />}
      {transcript ? <Transcript raw={transcript} /> : <Typography variant="body2" color="text.secondary">{live ? 'The transcript appears when the carrier sends it.' : 'No transcript for this call.'}</Typography>}
      <Box>
        <Typography variant="subtitle2" component="h3" sx={{ mb: 0.5 }}>What happened</Typography>
        {events.error && <Problem error={events.error} retry={events.reload} />}
        {events.data?.items.length === 0 && <Empty>Nothing was logged for this call.</Empty>}
        <Stack component="ol" aria-label="What happened" spacing={0.75} sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {events.data?.items.map((e) => (
            <Box component="li" key={e.id}>
              <Typography variant="body2" color={e.values.level === 'error' ? 'error' : undefined}>{str(e.values.message)}</Typography>
              <Typography variant="caption" color="text.secondary">{formatDateTime(e.createdAt)}{e.values.kind === 'workflow' && ' · Workflow step'}{typeof e.values.totalMs === 'number' && ` · answered in ${ms(e.values.totalMs)}`}</Typography>
            </Box>
          ))}
        </Stack>
      </Box>
    </Stack>
  );
}
