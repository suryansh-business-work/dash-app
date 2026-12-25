/** One bug at its own address (`?bug=`): where and how often it was seen, who it touched, the device it was last seen on, its stack and how its status changed. */
import {
  Card, DetailHero, DetailPage, Empty, formatDateTime, KeyValues, notifySuccess, orgApi, recordApi, request, StatusChip, useApi, useChoices, useConfirm, usePortal, withQuery,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import TableCell from '@mui/material/TableCell';
import TableRow from '@mui/material/TableRow';
import { useEffect, useState } from 'react';
import { numberOf, textOf, type BugPage } from './api.ts';
import { BugForm } from './BugForm.tsx';
import { Chip, Due, filesOf, Gallery, Plain, Rows, SelectField, Severity, To, useAct, useLink, useUrl } from './common.tsx';
import { ShareBug } from './ShareBug.tsx';

function Places({ page }: Readonly<{ page: BugPage }>) {
  if (page.environments.length === 0) return <Empty>No environment was noted for this bug.</Empty>;
  return (
    <Rows label="Seen in" heads={['Environment', 'Times seen', 'Last device', 'Version', 'Last seen']}>
      {page.environments.map((e) => (
        <TableRow key={e.environment}>
          <TableCell>{e.environment || 'Not said'}</TableCell>
          <TableCell>{e.count}</TableCell>
          <TableCell>{e.platform || '—'}</TableCell>
          <TableCell>{e.release || '—'}</TableCell>
          <TableCell>{e.lastSeenAt ? formatDateTime(e.lastSeenAt) : '—'}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

function Changes({ page }: Readonly<{ page: BugPage }>) {
  const statuses = useChoices('bugs', 'status');
  if (page.statusChanges.length === 0) return <Empty>The status has not changed since the bug was raised.</Empty>;
  return (
    <Rows label="Status changes" heads={['When', 'By', 'From', 'To']}>
      {page.statusChanges.map((c) => (
        <TableRow key={`${c.at}-${c.to}`}>
          <TableCell>{formatDateTime(c.at)}</TableCell>
          <TableCell>{c.by}</TableCell>
          <TableCell>{c.from ? statuses.label(c.from) : '—'}</TableCell>
          <TableCell>{c.to ? statuses.label(c.to) : '—'}</TableCell>
        </TableRow>
      ))}
    </Rows>
  );
}

/** How often the page looks again for a ticket that was asked for, and after how long. */
const LOOKS = 10;
const LOOK_EVERY_MS = 2000;

export function BugDetail({ id }: Readonly<{ id: string }>) {
  const { org } = usePortal();
  const url = useUrl();
  const link = useLink();
  const confirm = useConfirm();
  const { busy, act } = useAct();
  const [editing, setEditing] = useState(false);
  const [sharing, setSharing] = useState(false);
  const statuses = useChoices('bugs', 'status');
  const severities = useChoices('bugs', 'severity');
  const ticketStates = useChoices('bugs', 'ticketState');
  const { data, error, reload } = useApi<BugPage>(`${orgApi(org.slug)}/bugs/${id}/page`);
  const [looks, setLooks] = useState(0);
  const waiting = data?.bug.values.ticketState === 'asked';

  // Time Tracker makes the ticket a moment later: the page looks again until it is there.
  useEffect(() => {
    if (!waiting || looks >= LOOKS) return undefined;
    const timer = setTimeout(() => { setLooks(looks + 1); reload(); }, LOOK_EVERY_MS);
    return () => clearTimeout(timer);
  }, [waiting, looks, reload]);

  if (!data) return <DetailPage backTo={link('bugs')} backLabel="All bugs" hero={null} loading={!error} error={error} onRetry={reload} />;
  const { bug } = data;
  const t = (key: string) => textOf(bug, key);
  const people = numberOf(bug, 'people');
  const files = filesOf(bug.values.evidence);

  const setStatus = (status: string) => act(async () => {
    await request(recordApi(org.slug, 'bugs', id), { method: 'PUT', body: { version: bug.version, values: { ...bug.values, status } } });
    reload();
  }, 'Status changed.');
  const makeTicket = () => act(async () => {
    await request(`${orgApi(org.slug)}/bugs/${id}/ticket`, { method: 'POST' });
    setLooks(0);
    reload();
  }, 'Asked Time Tracker for a ticket.');
  const settled = ['closed', 'not-a-bug'].includes(t('status'));
  const remove = async () => {
    if (!await confirm({ title: 'Delete this bug?', message: 'It leaves the list. Its failures raise a new one if they happen again.', confirmLabel: 'Delete bug', destructive: true })) return;
    await act(async () => {
      await request(withQuery(recordApi(org.slug, 'bugs', id), `version=${bug.version}`), { method: 'DELETE' });
      url.set({ bug: '' });
    }, 'Bug deleted.');
  };

  return (
    <>
      <DetailPage
        backTo={link('bugs')} backLabel="All bugs"
        hero={
          <DetailHero
            title={t('title')} subtitle={bug.refs?.project?.title ?? ''}
            chips={
              <>
                <Chip value={t('status')} />
                <Severity value={t('severity')} label={severities.label(t('severity'))} />
                {t('found') && t('found') !== 'person' && <StatusChip label={`Found by ${t('found').replace('-', ' ')}`} />}
              </>
            }
            actions={
              <>
                <SelectField label="Status" width={160} disabled={busy} options={statuses.options} value={t('status')} onChange={(status) => void setStatus(status)} />
                {!t('ticket') && !settled && <Button variant="outlined" disabled={busy || (waiting && looks < LOOKS)} onClick={() => void makeTicket()}>Make a ticket</Button>}
                <Button color="inherit" variant="outlined" onClick={() => setSharing(true)}>Share</Button>
                <Button color="inherit" variant="outlined" onClick={() => setEditing(true)}>Edit</Button>
                <Button color="error" variant="outlined" disabled={busy} onClick={() => void remove()}>Delete</Button>
              </>
            }
          />
        }
        tabs={[
          { value: 'where', label: 'Where it was seen', count: data.environments.length, content: <Places page={data} /> },
          { value: 'stack', label: 'Stack', content: data.stack ? <Box component="pre" aria-label="Stack of the error" sx={{ m: 0, whiteSpace: 'pre-wrap', overflowWrap: 'anywhere', fontSize: 13 }}>{data.stack}</Box> : <Empty>No stack was sent with this bug.</Empty> },
          { value: 'status', label: 'Status changes', count: data.statusChanges.length, content: <Changes page={data} /> },
          { value: 'about', label: 'What happens', content: t('description') ? <Plain>{t('description')}</Plain> : <Empty>No description.</Empty> },
          { value: 'steps', label: 'Steps to see it', content: t('steps') ? <Plain>{t('steps')}</Plain> : <Empty>No steps yet. Edit the bug to add them.</Empty> },
        ]}
        side={
          <>
            <Card title="Details">
              <KeyValues columns={1} items={[
                ['Due', t('dueDate') && <Due day={t('dueDate')} waits={['open', 'in-progress'].includes(t('status'))} />],
                ['Times seen', String(numberOf(bug, 'occurrences') ?? 1)],
                ['People affected', people === null || people === 0 ? null : String(people)],
                ['Last device', data.lastDevice],
                ['Last seen', t('lastSeenAt') && formatDateTime(t('lastSeenAt'))],
                ['Environment', t('environment')], ['Version', t('build')], ['Assignee', t('assignee')],
                ['Ticket', t('ticket') ? <Link href={t('ticketLink')}>{`${t('ticket')} (${ticketStates.label(t('ticketState'))})`}</Link> : waiting && 'On its way'],
                ['Link', t('link') && <Link href={t('link')} target="_blank" rel="noreferrer">{t('link')}</Link>],
                ['Test case', bug.refs?.case && <To href={link('cases', { case: bug.refs.case.id })}>{bug.refs.case.title ?? 'A deleted case'}</To>],
                ['Failing test', t('testName')],
              ]} />
            </Card>
            {data.error && (
              <Card title="The error">
                <KeyValues columns={1} items={[
                  ['Kind', data.error.name], ['Message', data.error.message], ['Level', data.error.level], ['App', data.error.app], ['Page', data.error.page], ['Part', data.error.component],
                  ['First seen', data.error.firstSeenAt && formatDateTime(data.error.firstSeenAt)],
                ]} />
              </Card>
            )}
            {files.length > 0 && <Card title={`Files (${files.length})`}><Gallery files={files} /></Card>}
          </>
        }
      />
      {sharing && <ShareBug id={id} onClose={() => setSharing(false)} />}
      {editing && <BugForm record={bug} onClose={() => setEditing(false)} onSaved={() => { setEditing(false); reload(); notifySuccess('Bug saved.'); }} />}
    </>
  );
}
