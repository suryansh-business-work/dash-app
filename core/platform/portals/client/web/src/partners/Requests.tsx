/** What a partner asks: questions, another service, documents to check, each with its conversation. */
import { Card, Empty, Form, formatDateTime, FormSelect, FormSubmit, FormText, errorMessage, Loading, notifyError, notifySuccess, Problem, request, t, useApi, useConfirm, useParam, useSchemaForm } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import type { Case, Home, Paper, SentFile } from './api.ts';
import { FormFiles, ReplyForm, State, Thread, type Sending } from './common.tsx';
import { paperSchema, serviceSchema, supportSchema } from './schemas.ts';

type Shared = Readonly<{ path: string; home: Home; files: Sending; onChange: () => void }>;
const NONE: SentFile[] = [];
const idsOf = (files: SentFile[]) => files.map((f) => f.id);

export function Requests(props: Shared) {
  const { path, home, onChange } = props;
  const [open, setOpen] = useParam('case');
  const { data, error, reload } = useApi<{ items: Case[] }>(`${path}/cases`);
  const [asking, setAsking] = useState<'support' | 'service' | null>(null);
  if (open) return <One {...props} id={open} onBack={() => { setOpen(null); reload(); }} />;
  if (!data) return error ? <Problem error={error} retry={reload} /> : <Loading />;
  const sent = () => { setAsking(null); notifySuccess(t('Your request is sent.')); reload(); onChange(); };
  const more = home.services.filter((s) => !home.kinds.includes(s.value));
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button variant="contained" onClick={() => setAsking('support')}>{t('Ask a question')}</Button>
        {more.length > 0 && <Button variant="outlined" color="inherit" onClick={() => setAsking('service')}>{t('Ask for another service')}</Button>}
      </Stack>
      {asking === 'support' && <Question {...props} onSent={sent} onClose={() => setAsking(null)} />}
      {asking === 'service' && <Service {...props} options={more} onSent={sent} onClose={() => setAsking(null)} />}
      {data.items.length === 0 && <Empty>{t('You have not asked for anything yet.')}</Empty>}
      <Stack component="ul" aria-label={t('Requests')} spacing={1} sx={{ m: 0, p: 0, listStyle: 'none' }}>
        {data.items.map((c) => (
          <li key={c.id}>
            <Button variant="outlined" color="inherit" fullWidth onClick={() => setOpen(c.id)} sx={{ justifyContent: 'space-between', gap: 1, textAlign: 'left', overflowWrap: 'anywhere' }}>
              <span>{c.number} {c.title}</span><State of={c.status} />
            </Button>
          </li>
        ))}
      </Stack>
    </Stack>
  );
}

type New = Shared & { onSent: () => void; onClose: () => void };
const post = (path: string, body: unknown) => request(`${path}/cases`, { method: 'POST', body });

function Buttons({ onClose }: Readonly<{ onClose: () => void }>) {
  return (
    <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
      <FormSubmit busyLabel={t('Sending…')}>{t('Send')}</FormSubmit>
      <Button color="inherit" onClick={onClose}>{t('Cancel')}</Button>
    </Stack>
  );
}

function Question({ path, files, onSent, onClose }: New) {
  const form = useSchemaForm(supportSchema, {
    defaultValues: { title: '', text: '', files: NONE },
    onSubmit: async (v) => { await post(path, { kind: 'support', ...v, files: idsOf(v.files) }); onSent(); },
  });
  return (
    <Card title={t('Ask a question')}>
      <Form form={form} label={t('Ask a question')}>
        <FormText name="title" label={t('What is it about?')} required />
        <FormText name="text" label={t('Your message')} required multiline minRows={4} />
        <FormFiles name="files" label={t('Add files')} {...files} />
        <Buttons onClose={onClose} />
      </Form>
    </Card>
  );
}

function Service({ path, files, options, onSent, onClose }: New & { options: Home['services'] }) {
  const form = useSchemaForm(serviceSchema, {
    defaultValues: { about: '', text: '', files: NONE },
    onSubmit: async (v) => { await post(path, { kind: 'service', ...v, files: idsOf(v.files) }); onSent(); },
  });
  return (
    <Card title={t('Ask for another service')}>
      <Form form={form} label={t('Ask for another service')}>
        <FormSelect name="about" label={t('I also want to work as')} options={options} required />
        <FormText name="text" label={t('Anything we should know?')} multiline minRows={3} />
        <FormFiles name="files" label={t('Add files')} {...files} />
        <Buttons onClose={onClose} />
      </Form>
    </Card>
  );
}

function One({ path, home, files, id, onBack, onChange }: Shared & { id: string; onBack: () => void }) {
  const at = `${path}/cases/${encodeURIComponent(id)}`;
  const confirm = useConfirm();
  const { data: c, error, reload } = useApi<Case>(at);
  const back = <Button color="inherit" onClick={onBack} sx={{ alignSelf: 'flex-start' }}>{t('All requests')}</Button>;
  if (!c) return <Stack spacing={2}>{back}{error ? <Problem error={error} retry={reload} /> : <Loading />}</Stack>;
  const changed = () => { reload(); onChange(); };
  const takeBack = async () => {
    if (!(await confirm({ title: t('Take this request back?'), message: t('Nobody will read it any more.'), confirmLabel: t('Take it back'), destructive: true }))) return;
    await request(`${at}/withdraw`, { method: 'POST', body: {} }).then(changed, (e: unknown) => notifyError(errorMessage(e)));
  };
  const running = ['open', 'in-review', 'waiting'].includes(c.status);
  return (
    <Stack spacing={2}>
      {back}
      <Card title={`${c.number} ${c.title}`} action={<State of={c.status} />}>
        <Stack spacing={2}>
          <Typography variant="body2" color="text.secondary">{t('Sent {{when}}', { when: formatDateTime(c.createdAt) })}</Typography>
          {c.files.map((f) => <Link key={f.id} href={`${at}/files/${encodeURIComponent(f.id)}`} target="_blank" rel="noopener" sx={{ py: 1, overflowWrap: 'anywhere' }}>{f.name}</Link>)}
          {c.thread.length > 0 && <Thread lines={c.thread} org={home.org} />}
          {(running || c.status === 'closed') && <ReplyForm files={files} onSend={async (body) => { await request(at, { method: 'POST', body }); changed(); }} />}
          {running && <Button color="error" onClick={() => void takeBack()} sx={{ alignSelf: 'flex-start' }}>{t('Take this request back')}</Button>}
        </Stack>
      </Card>
    </Stack>
  );
}

/** The documents the organization asks every partner for, and where each stands. */
export function Papers({ path, home, files, onChange }: Shared) {
  return (
    <Stack spacing={2}>
      <Typography variant="body2">{t('Only you and the people who check them can open these documents.')}</Typography>
      {home.papers.map((p) => (
        <Card key={p.key} title={p.required ? p.label : t('{{paper}} (optional)', { paper: p.label })} action={<State of={p.status} />}>
          {['missing', 'declined'].includes(p.status) ? <SendPaper path={path} files={files} paper={p} onSent={onChange} /> : null}
          {p.case && <Button component={RouterLink} to={`?selectedtab=requests&case=${p.case}`} color="inherit">{t('See what was sent')}</Button>}
        </Card>
      ))}
    </Stack>
  );
}

function SendPaper({ path, files, paper, onSent }: Readonly<{ path: string; files: Sending; paper: Paper; onSent: () => void }>) {
  const form = useSchemaForm(paperSchema, {
    defaultValues: { text: '', files: NONE },
    onSubmit: async (v) => {
      await post(path, { kind: 'document', about: paper.key, text: v.text, files: idsOf(v.files) });
      notifySuccess(t('Your document is sent.'));
      onSent();
    },
  });
  return (
    <Form form={form} label={paper.label}>
      <FormFiles name="files" label={t('Add the document')} {...files} />
      <FormText name="text" label={t('A note (optional)')} multiline />
      <FormSubmit busyLabel={t('Sending…')} sx={{ alignSelf: 'flex-start' }}>{t('Send')}</FormSubmit>
    </Form>
  );
}
