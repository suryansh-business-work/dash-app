/**
 * Errors of the organization's own apps: the same error is one line, however often it happens. Opening one shows its
 * days and its stack, and offers what to do with it: assign, resolve, ignore, make an issue or report a bug.
 */
import {
  Card, CodeBlock, DayBars, DetailDrawer, formatDateTime, KeyValues, ModuleDataTable, PanelSection, SectionHeader, usePortal, type PortalRecord,
} from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useRef, useState } from 'react';
import { errorsPath, errorSummaryPath, fixPrompt, sendError, str, triageError, type DayCount, type ErrorDetail, type ErrorSummary } from './api.ts';
import { copy, Loaded, Stats, Status, useAct } from './common.tsx';

const LIVE = ['error-groups'];

function Days({ label, days }: Readonly<{ label: string; days: DayCount[] }>) {
  return <DayBars label={label} bars={days.map((d) => ({ key: d.day, text: `${d.day}: ${d.count}`, parts: [{ value: d.count, color: 'error.main' }] }))} />;
}

export function Errors({ title }: Readonly<{ title: string }>) {
  const { org, definition } = usePortal();
  const module = definition.modules.find((m) => m.id === 'error-groups')!;
  const [opened, setOpened] = useState<PortalRecord | null>(null);
  const refetch = useRef<(() => void) | null>(null);
  const { busy, act } = useAct();
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Errors your apps send to the Logs portal, counted together. A resolved error that happens again opens by itself."
        actions={<Button variant="outlined" color="inherit" disabled={busy} onClick={() => void act(() => copyPrompt(org.slug), 'Copied. Paste it to your coding assistant.')}>Copy fix prompt for open errors</Button>}
      />
      <Loaded<ErrorSummary> path={errorSummaryPath(org.slug)} live={LIVE}>
        {(s) => (
          <>
            <Stats items={[['Open errors', s.open], ['New today', s.newToday], ['Came back', s.cameBack], ['Today', s.today, `${s.usual} on a usual day`]]} />
            <Card title="Errors per day"><Days label="Errors per day" days={s.days} /></Card>
          </>
        )}
      </Loaded>
      <ModuleDataTable module={module} tableId="tech-errors" onRowClick={setOpened} refetchRef={refetch} emptyText="No error was reported." />
      <DetailDrawer open={opened !== null} onClose={() => setOpened(null)} title={str(opened?.values.title)} subtitle={str(opened?.values.app)} width="md">
        {opened && (
          <Loaded<ErrorDetail> path={errorsPath(org.slug, opened.id)}>
            {(d, reload) => <Detail key={d.error.version} detail={d} reload={() => { reload(); refetch.current!(); }} />}
          </Loaded>
        )}
      </DetailDrawer>
    </Stack>
  );
}

/** Words for a coding assistant, on the clipboard. */
const copyPrompt = async (org: string, id?: string) => copy((await fixPrompt(org, id)).text);

const time = (v: unknown) => (v ? formatDateTime(str(v)) : null);

function Detail({ detail: { error, days }, reload }: Readonly<{ detail: ErrorDetail; reload: () => void }>) {
  const { org } = usePortal();
  const { busy, act } = useAct();
  const v = error.values;
  const [assignee, setAssignee] = useState(str(v.assignee));
  const triage = (change: { status?: string; assignee?: string }, done: string) =>
    void act(() => triageError(org.slug, error.id, { ...change, version: error.version }).then(reload), done);
  const send = (to: 'issue' | 'bug', done: string) => void act(() => sendError(org.slug, error.id, to).then(reload), done);
  const button = (label: string, show: boolean, onClick: () => void) =>
    show && <Button variant="outlined" color="inherit" disabled={busy} onClick={onClick}>{label}</Button>;
  return (
    <>
      <PanelSection title="What to do">
        <Stack direction="row" sx={{ flexWrap: 'wrap', gap: 1, mb: 2 }}>
          {button('Resolve', v.status !== 'resolved', () => triage({ status: 'resolved' }, 'Resolved. It opens again if it comes back.'))}
          {button('Ignore', v.status !== 'ignored', () => triage({ status: 'ignored' }, 'Ignored.'))}
          {button('Open again', v.status !== 'open', () => triage({ status: 'open' }, 'Open again.'))}
          {button('Create an issue', !v.issue, () => send('issue', 'The issue is made.'))}
          {button('Create a bug', !v.bugAt, () => send('bug', 'Sent to the Tests portal.'))}
          {button('Copy fix prompt', true, () => void act(() => copyPrompt(org.slug, error.id), 'Copied. Paste it to your coding assistant.'))}
        </Stack>
        <Stack direction="row" spacing={1}>
          <TextField label="Who looks into it" type="email" value={assignee} onChange={(e) => setAssignee(e.target.value)} fullWidth />
          <Button color="inherit" disabled={busy || assignee.trim() === str(v.assignee)} onClick={() => triage({ assignee: assignee.trim() }, 'Saved.')}>Assign</Button>
        </Stack>
      </PanelSection>
      <PanelSection title="The last days"><Days label="This error per day" days={days} /></PanelSection>
      <PanelSection title="Details">
        <KeyValues
          items={[
            ['State', <Status key="s" value={v.status} />], ['Times', String(v.count)],
            ['First seen', time(v.firstSeenAt)], ['Last seen', time(v.lastSeenAt)],
            ['First release', str(v.firstRelease)], ['Last release', str(v.lastRelease)],
            ['Page', str(v.page)], ['Component', str(v.component)],
            ['Environment', str(v.environment)], ['Platform', str(v.platform)],
            ['Issue', error.refs?.issue?.title], ['Bug sent', time(v.bugAt)],
          ]}
        />
      </PanelSection>
      <PanelSection title="What it said">
        <CodeBlock label="Message" text={str(v.message)} />
        {str(v.stack) && <CodeBlock label="Stack" text={str(v.stack)} />}
      </PanelSection>
    </>
  );
}
