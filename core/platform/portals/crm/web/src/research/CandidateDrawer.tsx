/**
 * The candidate drawer: score, outcome, duplicates, facts, sources, the breakdown, the evidence, what is still
 * missing, the checks that could not run, and the decision. Reject and Add to CRM while it is new; a lead that is in
 * the CRM already can get the details it lacks.
 */
import { DetailDrawer, errorMessage, formatDateTime, Loading, notifyError, notifySuccess, PanelSection, ScoreRing, StatusChip } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useEffect, useState } from 'react';
import { bandTone, QualificationChip } from '../common.tsx';
import { addMissing, getCandidate, SOURCE_LABEL, STATUS, type CandidateDetail } from './api.ts';

const VIA: Record<string, string> = { manual: 'Manual', mcp: 'MCP', ai: 'AI', system: 'System' };
const ITEM_TONE = { verified: 'good', failed: 'bad', pending: 'warn' } as const;

function Fact({ label, children }: Readonly<{ label: string; children: React.ReactNode }>) {
  return (
    <Stack direction="row" spacing={1}>
      <Typography variant="body2" color="text.secondary" sx={{ minWidth: 110 }}>{label}</Typography>
      <Typography variant="body2" component="div" sx={{ minWidth: 0, overflowWrap: 'anywhere' }}>{children}</Typography>
    </Stack>
  );
}

export function CandidateDrawer({ org, id, onClose, onApprove, onReject, onMerged, leadHref, reloadKey }: Readonly<{
  org: string;
  id: string | null;
  onClose: () => void;
  onApprove: (id: string) => void;
  onReject: (id: string) => void;
  onMerged: () => void;
  leadHref: (id: string) => string;
  reloadKey: number;
}>) {
  const [data, setData] = useState<CandidateDetail | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    if (!id) return;
    let live = true;
    setData(null);
    setError('');
    getCandidate(org, id).then((d) => live && setData(d), (e: unknown) => live && setError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [org, id, reloadKey]);

  const c = data?.candidate;
  const isNew = c?.status === 'new';
  const merge = (lead: string) => addMissing(org, lead, { candidate: id! }).then((said) => { notifySuccess(said); onMerged(); }, (e: unknown) => notifyError(errorMessage(e)));
  return (
    <DetailDrawer
      open={Boolean(id)}
      onClose={onClose}
      title={c?.name ?? 'Candidate'}
      subtitle={c ? [c.category, c.city].filter(Boolean).join(' · ') : undefined}
      footer={c && (
        <>
          <Button color="error" disabled={!isNew} onClick={() => onReject(c.id)}>Reject</Button>
          <Button variant="contained" disabled={!isNew} onClick={() => onApprove(c.id)}>Add to CRM</Button>
        </>
      )}
    >
      {error && <Alert severity="error">{error}</Alert>}
      {!data && !error && <Loading />}
      {data && c && (
        <Stack spacing={2}>
          <Stack direction="row" spacing={2} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
            <ScoreRing score={c.score} size={64} label="Quality score" />
            {c.classification && <StatusChip label={c.classification} tone={bandTone(c.tone)} />}
            <QualificationChip value={c.qualification} />
            <StatusChip label={STATUS[c.status].label} tone={STATUS[c.status].tone} />
          </Stack>
          <Typography variant="body2" aria-label="Outcome">{data.outcome}</Typography>
          {data.duplicates.length > 0 && (
            <Alert severity="warning">
              <Typography variant="body2" sx={{ fontWeight: 600 }}>{`Already in the CRM as ${data.duplicates.length} leads`}</Typography>
              {data.duplicates.map((d) => (
                <Stack key={d.id} direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
                  <span><Link href={leadHref(d.id)}>{d.name || d.id}</Link>{` · ${d.matched}`}</span>
                  <Button size="small" color="inherit" aria-label={`Add missing details to ${d.name || d.id}`} onClick={() => void merge(d.id)}>Add missing details</Button>
                </Stack>
              ))}
            </Alert>
          )}
          <PanelSection title="Details">
            <Stack spacing={0.5}>
              <Fact label="Location">{[data.facts.area, data.facts.city].filter(Boolean).join(', ') || '—'}</Fact>
              {data.facts.address && <Fact label="Address">{data.facts.address}</Fact>}
              {data.facts.category && <Fact label="Category">{data.facts.category}</Fact>}
              {data.facts.phones.length > 0 && <Fact label="Phones">{data.facts.phones.join(', ')}</Fact>}
              {data.facts.emails.length > 0 && <Fact label="Emails">{data.facts.emails.join(', ')}</Fact>}
              {data.facts.website && <Fact label="Website"><Link variant="body2" href={data.facts.website} target="_blank" rel="noreferrer">{data.facts.website}</Link></Fact>}
              {data.facts.socialProfile && <Fact label="Social profile"><Link variant="body2" href={data.facts.socialProfile} target="_blank" rel="noreferrer">{data.facts.socialProfile}</Link></Fact>}
              {data.facts.description && <Fact label="Description">{data.facts.description}</Fact>}
            </Stack>
          </PanelSection>
          <PanelSection title="Found on">
            {data.sources.length === 0 ? <Typography variant="body2" color="text.secondary">No source pages.</Typography> : (
              <Stack spacing={1}>
                {data.sources.map((s) => (
                  <div key={s.url}>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                      <Chip size="small" label={SOURCE_LABEL[s.kind] ?? s.kind} />
                      <Link href={s.url} target="_blank" rel="noreferrer" sx={{ overflowWrap: 'anywhere' }}>{s.title || s.url}</Link>
                    </Stack>
                    {s.text && <Typography variant="body2" color="text.secondary" sx={{ display: '-webkit-box', WebkitLineClamp: 3, WebkitBoxOrient: 'vertical', overflow: 'hidden' }}>{s.text}</Typography>}
                  </div>
                ))}
              </Stack>
            )}
          </PanelSection>
          {data.result && (
            <PanelSection title="Score breakdown">
              <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5, mb: 1 }} aria-label="Gates">
                {data.result.gates.map((g) => <StatusChip key={g.key} label={`${g.name}: ${g.state}`} tone={g.state === 'passed' ? 'good' : g.state === 'failed' ? 'bad' : 'warn'} />)}
              </Stack>
              <Stack spacing={1}>
                {data.result.criteria.map((cr) => (
                  <div key={cr.key}>
                    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                      <Typography variant="body2" sx={{ fontWeight: 600, flexGrow: 1 }}>{cr.name}</Typography>
                      <Typography variant="body2">{`${cr.earned}/${cr.max}`}</Typography>
                      <StatusChip label={cr.status} tone={cr.status === 'verified' ? 'good' : cr.status === 'failed' ? 'bad' : 'warn'} />
                    </Stack>
                    {cr.items.map((i) => (
                      <Typography key={i.key} variant="body2" color="text.secondary" sx={{ pl: 2 }}>{`${i.name} · ${i.earned}/${i.points} · ${i.status}`}</Typography>
                    ))}
                  </div>
                ))}
              </Stack>
            </PanelSection>
          )}
          <PanelSection title="Evidence">
            {!data.evidence || Object.keys(data.evidence).length === 0 ? <Typography variant="body2" color="text.secondary">No evidence recorded yet.</Typography> : (
              <Stack spacing={1}>
                {Object.entries(data.evidence).map(([key, e]) => {
                  const name = data.result?.criteria.flatMap((cr) => cr.items).find((i) => i.key === key)?.name ?? key;
                  return (
                    <div key={key}>
                      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 0.5 }}>
                        <Typography variant="body2" sx={{ fontWeight: 600 }}>{name}</Typography>
                        <StatusChip label={e.status} tone={ITEM_TONE[e.status as keyof typeof ITEM_TONE] ?? 'neutral'} />
                        {e.via && <Chip size="small" variant="outlined" label={VIA[e.via] ?? e.via} />}
                      </Stack>
                      {(e.evidence || e.note) && <Typography variant="body2">{e.evidence || e.note}</Typography>}
                      {e.source && <Link variant="body2" href={e.source} target="_blank" rel="noreferrer">{e.source}</Link>}
                      {e.notes && <Typography variant="body2" color="text.secondary">{e.notes}</Typography>}
                      {e.by && <Typography variant="caption" color="text.secondary">{`Recorded by ${e.by}${e.at ? ` on ${formatDateTime(e.at)}` : ''}`}</Typography>}
                    </div>
                  );
                })}
              </Stack>
            )}
          </PanelSection>
          {data.missing.length > 0 && (
            <PanelSection title="Missing evidence">
              <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 0.5 }}>{data.missing.map((m) => <Chip key={m.key} size="small" label={m.name} />)}</Stack>
            </PanelSection>
          )}
          {data.skipped.length > 0 && (
            <PanelSection title="Checks that could not run">
              {data.skipped.map((s) => <Typography key={`${s.check}-${s.item}`} variant="body2">{`${s.item || s.check}: ${s.reason}`}</Typography>)}
            </PanelSection>
          )}
          {(data.decision.by || data.decision.lead || data.decision.note) && (
            <PanelSection title="Decision">
              {data.decision.by && <Typography variant="body2">{`Decided by ${data.decision.by}${data.decision.at ? ` on ${formatDateTime(data.decision.at)}` : ''}`}</Typography>}
              {data.decision.note && <Typography variant="body2" color="text.secondary">{data.decision.note}</Typography>}
              {data.decision.lead && <Link href={leadHref(data.decision.lead)}>Open the CRM lead</Link>}
            </PanelSection>
          )}
        </Stack>
      )}
    </DetailDrawer>
  );
}
