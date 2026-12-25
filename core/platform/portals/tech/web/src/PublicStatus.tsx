/**
 * The status page: what every service does now and did the last 90 days, open incidents with their updates, planned
 * work and what is over. Visitors read it without sign-in, may report a problem and ask for emails about incidents; the
 * Status page section shows the same board as a preview.
 */
import { Card, Form, formatDateTime, FormSelect, FormSubmit, FormText, request, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { PageIncident, PublicStatus } from './api.ts';
import { percent, RobotTrap, Status, UptimeBars, useAct } from './common.tsx';
import { PictureField, type Sent } from './pictures.tsx';
import { lookUpSchema, reportSchema, subscribeSchema } from './schemas.ts';

const OVERALL: Record<string, { tone: 'success' | 'warning' | 'error' | 'info'; text: string }> = {
  operational: { tone: 'success', text: 'Everything works.' },
  degraded: { tone: 'warning', text: 'Some services have trouble.' },
  partial: { tone: 'error', text: 'Some services are down.' },
  down: { tone: 'error', text: 'Our services are down.' },
  maintenance: { tone: 'info', text: 'Planned work is going on.' },
};

const when = (at: string | null) => (at ? formatDateTime(at) : '');

function Incident({ incident: i }: Readonly<{ incident: PageIncident }>) {
  return (
    <Box component="article" sx={{ '& + &': { mt: 2, pt: 2, borderTop: 1, borderColor: 'divider' } }}>
      <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
        <Typography variant="subtitle1" component="h3">{i.title}</Typography>
        <Status value={i.status} />
      </Stack>
      <Typography variant="caption" color="text.secondary" component="p">
        {[when(i.startedAt), i.resolvedAt && `resolved ${when(i.resolvedAt)}`, i.services?.join(', ')].filter(Boolean).join(' · ')}
      </Typography>
      {i.impact && <Typography variant="body2" sx={{ mt: 1 }}>{i.impact}</Typography>}
      {i.updates.length > 0 && (
        <Box component="ul" aria-label={`Updates: ${i.title}`} sx={{ m: 0, mt: 1, pl: 2 }}>
          {i.updates.map((u) => (
            <Typography key={`${u.at}${u.message}`} component="li" variant="body2" sx={{ mb: 0.5, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>
              {u.message} <Typography variant="caption" color="text.secondary">{when(u.at)}</Typography>
            </Typography>
          ))}
        </Box>
      )}
    </Box>
  );
}

export function StatusBoard({ page }: Readonly<{ page: PublicStatus }>) {
  const overall = OVERALL[page.overall] ?? OVERALL.operational!;
  const groups = [...new Set(page.services.map((s) => s.group ?? ''))].sort();
  return (
    <Stack spacing={2}>
      <Alert severity={overall.tone}>
        {overall.text}{page.checkedAt && ` Checked ${when(page.checkedAt)}.`}
      </Alert>
      {page.open.length > 0 && <Card title="Happening now">{page.open.map((i) => <Incident key={`${i.title}${i.startedAt}`} incident={i} />)}</Card>}
      {page.maintenance.length > 0 && (
        <Card title="Planned work">
          {page.maintenance.map((m) => (
            <Box key={`${m.title}${m.startsAt}`} sx={{ '& + &': { mt: 1.5 } }}>
              <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1 }}>
                <Typography variant="subtitle1" component="h3">{m.title}</Typography>
                <Status value={m.status} />
              </Stack>
              <Typography variant="caption" color="text.secondary" component="p">{when(m.startsAt)} to {when(m.endsAt)}{m.services?.length ? ` · ${m.services.join(', ')}` : ''}</Typography>
              {m.details && <Typography variant="body2">{m.details}</Typography>}
            </Box>
          ))}
        </Card>
      )}
      {groups.map((group) => (
        <Card key={group} title={group || 'Services'}>
          {page.services.filter((s) => (s.group ?? '') === group).map((s) => (
            <Box key={s.name} sx={{ '& + &': { mt: 2 } }}>
              <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', gap: 1, mb: 0.5 }}>
                <Typography variant="body2" sx={{ fontWeight: 600, flexGrow: 1 }}>{s.name}</Typography>
                <Typography variant="caption" color="text.secondary">{percent(s.uptime)} in 90 days</Typography>
                <Status value={s.state} />
              </Stack>
              {s.description && <Typography variant="caption" color="text.secondary" component="p" sx={{ mb: 0.5 }}>{s.description}</Typography>}
              <UptimeBars label={`${s.name}, day by day`} days={s.days} />
            </Box>
          ))}
        </Card>
      ))}
      {page.past.length > 0 && <Card title="Past incidents">{page.past.map((i) => <Incident key={`${i.title}${i.startedAt}`} incident={i} />)}</Card>}
    </Stack>
  );
}

/** "Something is wrong?": what a visitor saw. */
function ReportForm({ token, path, services }: Readonly<{ token: string; path: string; services: string[] }>) {
  const [sent, setSent] = useState<{ number?: string } | null>(null);
  const [pictures, setPictures] = useState<Sent[]>([]);
  const form = useSchemaForm(reportSchema, {
    defaultValues: { summary: '', details: '', email: '', service: '', website: '' },
    onSubmit: async (report) => {
      setSent(await request<{ number?: string }>(path, { method: 'POST', body: { ...report, screenshots: pictures.map((p) => p.id) } }));
    },
  });
  return (
    <Card title="Something is wrong?">
      {sent ? (
        <Alert severity="success">
          Thank you. The team has your report.
          {sent.number && <> Its number is <strong>{sent.number}</strong>: note it down, it shows you below how the report stands.</>}
        </Alert>
      ) : (
        <Form form={form}>
          <FormText name="summary" label="What went wrong" required />
          {services.length > 0 && <FormSelect name="service" label="Where" none="I am not sure" options={services.map((s) => ({ value: s, label: s }))} />}
          <FormText name="details" label="What were you doing?" multiline minRows={3} />
          <PictureField token={token} sent={pictures} onChange={setPictures} />
          <FormText name="email" label="Your email (optional)" hint="We write to it when your report moves on." type="email" autoComplete="email" />
          <RobotTrap form={form} />
          <FormSubmit busyLabel="Sending…" sx={{ alignSelf: 'flex-start' }}>Send report</FormSubmit>
        </Form>
      )}
    </Card>
  );
}

type Found = { number: string; summary: string; status: string; said: string | null; reportedAt: string; changedAt: string };
const STANDS: Record<string, string> = { open: 'We have it, and look into it soon.', investigating: 'We are looking into it.', resolved: 'It is solved.', dismissed: 'We closed it.' };

/** How a report stands, for whoever has its number. The link in our emails brings the number along. */
function LookUpForm({ path }: Readonly<{ path: string }>) {
  const [found, setFound] = useState<Found | null>(null);
  const form = useSchemaForm(lookUpSchema, {
    defaultValues: { number: new URLSearchParams(window.location.search).get('report') ?? '' },
    onSubmit: async (asked) => {
      setFound(null);
      setFound(await request<Found>(path, { method: 'POST', body: { step: 'look-up', ...asked } }));
    },
  });
  return (
    <Card title="Follow your report">
      <Form form={form}>
        <FormText name="number" label="Number of your report" hint="It was shown when you sent it, and is in our emails about it." />
        <FormSubmit busyLabel="Looking…" sx={{ alignSelf: 'flex-start' }}>Show how it stands</FormSubmit>
      </Form>
      {found && (
        <Alert severity={found.status === 'resolved' ? 'success' : 'info'} sx={{ mt: 2 }}>
          <Typography variant="subtitle2" component="h3">{found.summary}</Typography>
          {STANDS[found.status]}{found.said && ` ${found.said}`}
          <Typography variant="caption" component="div">Reported {when(found.reportedAt)}, last changed {when(found.changedAt)}</Typography>
        </Alert>
      )}
    </Card>
  );
}

export type MailState = { state: string; email?: string };

/** Emails about incidents: the address is asked to confirm, so nobody subscribes somebody else. */
function SubscribeForm({ path }: Readonly<{ path: string }>) {
  const [sent, setSent] = useState(false);
  const form = useSchemaForm(subscribeSchema, {
    defaultValues: { email: '', website: '' },
    onSubmit: async (who) => {
      await request(path, { method: 'POST', body: { step: 'subscribe', ...who } });
      setSent(true);
    },
  });
  return (
    <Card title="Hear about incidents and planned work by email">
      {sent ? <Alert severity="success">Look in your inbox: the emails start once you confirm the address there.</Alert> : (
        <Form form={form}>
          <Typography variant="body2">An email when something breaks, when there is news, when it works again, and before planned work. Every one has a link to stop them.</Typography>
          <FormText name="email" label="Your email address" type="email" autoComplete="email" required />
          <RobotTrap form={form} />
          <FormSubmit busyLabel="Sending…" sx={{ alignSelf: 'flex-start' }}>Send me emails</FormSubmit>
        </Form>
      )}
    </Card>
  );
}

const MAIL: Record<string, { text: string; to: boolean; button: string }> = {
  waiting: { text: 'gets an email about every incident and planned work once you confirm it.', to: true, button: 'Yes, send me emails' },
  confirmed: { text: 'gets an email about every incident and planned work.', to: false, button: 'Stop the emails' },
  gone: { text: 'gets no emails any more.', to: true, button: 'Send them again' },
};

/** Where the link in an email leads: confirming the address, or stopping the emails. Opening it changes nothing. */
export function StatusMail({ path, first }: Readonly<{ path: string; first: MailState }>) {
  const { busy, act } = useAct();
  const [now, setNow] = useState(first);
  const { text, to, button } = MAIL[now.state] ?? MAIL.gone!;
  const choose = () => act(async () => setNow({ email: first.email, ...(await request<MailState>(path, { method: 'POST', body: { get: to } })) }), 'Saved.');
  return (
    <Card>
      <Stack spacing={1.5} sx={{ alignItems: 'flex-start' }}>
        <Typography variant="body2" sx={{ overflowWrap: 'anywhere' }}><strong>{now.email || 'This address'}</strong> {text}</Typography>
        <Button variant="contained" color="inherit" disabled={busy} onClick={() => void choose()}>{button}</Button>
      </Stack>
    </Card>
  );
}

export function StatusVisitor({ token, path, page }: Readonly<{ token: string; path: string; page: PublicStatus }>) {
  return (
    <>
      <StatusBoard page={page} />
      {page.acceptSubscribers && <SubscribeForm path={path} />}
      {page.acceptReports && <ReportForm token={token} path={path} services={page.services.map((s) => s.name)} />}
      {page.acceptReports && <LookUpForm path={path} />}
    </>
  );
}
