import {
  type AnySchema, Card, FormDialog, FormSelect, FormStaff, FormSwitch, FormText, SectionHeader, StaffPicker, Stat, useApi, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Menu from '@mui/material/Menu';
import MenuItem from '@mui/material/MenuItem';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { BudgetCard } from './Budget.tsx';
import { askForMore, blockLimit, giveExtra, limitsPath, myLimitPath, resetLimit, setLimit, str, type Allowance, type LimitsOverview, type MyLimit } from './api.ts';
import { CHANNELS, count, Figures, Loading, OpenName, Problem, Rows, StateChip, usd, useIsAdmin, useOpened, when, DECIMAL } from './common.tsx';
import { PersonDrawer, Usage } from './Person.tsx';
import { limitSchemas, requestSchema } from './schemas.ts';

const nameOf = (a: Pick<Allowance, 'scope' | 'key'>) => (a.scope === 'channel' ? CHANNELS[a.key] ?? a.key : a.key);
/** Ask an admin for more AI usage: an amount and what it is for. */
export function RequestDialog({ onDone, onClose }: Readonly<{ onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(requestSchema, {
    defaultValues: { amountUsd: '', reason: '' },
    onSubmit: async (body) => {
      await askForMore(org.slug, body);
      onDone();
    },
  });
  return (
    <FormDialog
      title="Ask for more AI usage"
      description="An admin sees your request with what you used so far, and answers it."
      submitLabel="Send request"
      busyLabel="Sending…"
      onClose={onClose}
      form={form}
    >
      <FormText name="amountUsd" label="Extra USD" slotProps={DECIMAL} required />
      <FormText name="reason" label="What it is for" hint="10 to 500 characters" multiline minRows={3} required />
    </FormDialog>
  );
}

/** The signed-in person's own allowance this period, and asking for more. */
export function MyAllowance() {
  const { org } = usePortal();
  const { data, error, reload } = useApi<MyLimit>(myLimitPath(org.slug));
  const [asking, setAsking] = useState(false);
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  const waiting = data.requests.some((r) => r.values.status === 'pending');
  const latest = data.requests.at(-1);
  return (
    <Card
      title="Your AI usage"
      action={<Button size="small" variant="outlined" color="inherit" disabled={waiting} onClick={() => setAsking(true)}>Ask for more</Button>}
    >
      <Stack spacing={1}>
        {data.enabled && data.budget.state === 'reached' && <Alert severity="warning">{`The AI budget of your organization for this month is used up. AI starts again ${when(data.budget.resetsAt)}.`}</Alert>}
        {!data.enabled && <Alert severity="info">Limits are switched off: nobody is stopped.</Alert>}
        <Stack direction="row" sx={{ alignItems: 'center', gap: 1 }}>
          <Usage a={data.allowance} />
          <StateChip state={data.allowance.state} />
        </Stack>
        <Typography variant="caption" color="text.secondary">{`Starts again ${when(data.resetsAt)}.`}</Typography>
        {waiting && <Alert severity="info">You already have a request waiting for an answer.</Alert>}
        {!waiting && latest?.values.status === 'rejected' && <Alert severity="warning">{`Your last request was declined: ${str(latest.values.decisionNote) || 'no reason given'}`}</Alert>}
      </Stack>
      {asking && <RequestDialog onClose={() => setAsking(false)} onDone={() => { setAsking(false); reload(); }} />}
    </Card>
  );
}

type Action = 'set' | 'extra' | 'block' | 'reset';
type Open = { action: Action; row: Allowance | null };
const SEND = { set: setLimit, extra: giveExtra, block: blockLimit, reset: resetLimit };
const SCOPES = [{ value: 'person', label: 'A person' }, { value: 'channel', label: 'A channel' }, { value: 'app', label: 'An app' }];

/** Set a limit (new target, or a row), give extra, switch off and on, or go back to the default. */
function ActionDialog({ open, onDone, onClose }: Readonly<{ open: Open; onDone: () => void; onClose: () => void }>) {
  const { org } = usePortal();
  const row = open.row;
  const blocked = row?.state === 'blocked';
  const form = useSchemaForm(limitSchemas[open.action] as AnySchema, {
    defaultValues: {
      scope: row?.scope ?? 'person', target: row?.key ?? '', amountUsd: '',
      limitUsd: row?.custom && row.limitUsd !== null ? row.limitUsd - row.bonusUsd : '',
      limitTokens: row?.custom ? row.limitTokens : '',
      unlimited: row?.state === 'unlimited' && row.custom,
      note: open.action === 'set' ? row?.note ?? '' : '',
    },
    onSubmit: async (values) => {
      await SEND[open.action](org.slug, open.action === 'block' ? { ...values, blocked: !blocked } : values);
      onDone();
    },
  });
  const [scope, unlimited] = form.watch(['scope', 'unlimited']);
  const who = row ? nameOf(row) : '';
  const titles: Record<Action, string> = {
    set: row ? `Limit for ${who}` : 'Set a limit',
    extra: `Give ${who} extra this period`,
    block: blocked ? `Switch AI back on for ${who}?` : `Switch off AI for ${who}?`,
    reset: `Back to the default for ${who}?`,
  };
  return (
    <FormDialog
      title={titles[open.action]}
      submitLabel={open.action === 'block' ? (blocked ? 'Switch on' : 'Switch off') : open.action === 'reset' ? 'Use the default' : 'Save'}
      danger={open.action === 'block' && !blocked}
      onClose={onClose}
      form={form}
    >
      {!row && (
        <Stack direction="row" sx={{ gap: 1 }}>
          <FormSelect name="scope" label="For" onChange={() => form.setValue('target', '')} options={SCOPES} fullWidth={false} sx={{ minWidth: 140 }} />
          {scope === 'channel' && <FormSelect name="target" label="Channel" options={Object.entries(CHANNELS).map(([value, label]) => ({ value, label }))} />}
          {scope === 'person' && <Box sx={{ flexGrow: 1 }}><FormStaff name="target" label="Person" required /></Box>}
          {scope === 'app' && <FormText name="target" label="App or portal id" />}
        </Stack>
      )}
      {open.action === 'set' && (
        <>
          <FormSwitch name="unlimited" label="No limit" />
          {!unlimited && (
            <>
              <FormText name="limitUsd" label="USD per period" hint="Empty follows the default." slotProps={DECIMAL} />
              <FormText name="limitTokens" label="Tokens per period" hint="Empty: no token limit." slotProps={DECIMAL} />
            </>
          )}
        </>
      )}
      {open.action === 'extra' && (
        <>
          <Typography variant="body2" color="text.secondary">Extra counts for this period only, on top of the limit.</Typography>
          <FormText name="amountUsd" label="Extra USD" slotProps={DECIMAL} required />
        </>
      )}
      {open.action === 'block' && (
        <Typography variant="body2" color="text.secondary">
          {blocked ? 'Calls run again, within the limit.' : 'Every call is refused until it is switched on again, whatever is left of the limit.'}
        </Typography>
      )}
      {open.action === 'reset'
        ? <Typography variant="body2" color="text.secondary">The custom limit and this period&apos;s extra go. A switch-off stays until it is lifted.</Typography>
        : open.action !== 'set' && <FormText name="note" label="Note" />}
      {open.action === 'set' && (
        <MoreFields title={t('More options')}>
          <FormText name="note" label="Note" />
        </MoreFields>
      )}
    </FormDialog>
  );
}

function RowActions({ row, own, onPick }: Readonly<{ row: Allowance; own: boolean; onPick: (a: Action) => void }>) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const pick = (a: Action) => { setAnchor(null); onPick(a); };
  if (own) return <Typography variant="caption" color="text.secondary">Your own</Typography>;
  return (
    <>
      <Button size="small" color="inherit" onClick={(e) => setAnchor(e.currentTarget)} aria-label={`Change ${nameOf(row)}`}>Change</Button>
      <Menu anchorEl={anchor} open={!!anchor} onClose={() => setAnchor(null)}>
        <MenuItem onClick={() => pick('set')}>Set limit</MenuItem>
        <MenuItem onClick={() => pick('extra')} disabled={row.limitUsd === null}>Give extra this period</MenuItem>
        <MenuItem onClick={() => pick('block')}>{row.state === 'blocked' ? 'Switch AI on' : 'Switch AI off'}</MenuItem>
        <MenuItem onClick={() => pick('reset')} disabled={!row.custom && row.bonusUsd === 0}>Back to the default</MenuItem>
      </Menu>
    </>
  );
}

type TableProps = Readonly<{ rows: Allowance[]; label: string; first: string; ownRow: (row: Allowance) => boolean; onPick: (row: Allowance, a: Action) => void; onOpen: (row: Allowance) => void }>;

function AllowanceTable({ rows, label, first, ownRow, onPick, onOpen }: TableProps) {
  return (
    <Rows
      label={label} rows={rows} id={(r) => `${r.scope}:${r.key}`} empty="Nobody has used AI in this period yet."
      cols={[
        { head: first, cell: (r) => (r.scope === 'person' ? <OpenName name={r.key} hint={r.note} onOpen={() => onOpen(r)} /> : <>{nameOf(r)}{r.note && <Typography variant="caption" color="text.secondary" component="div">{r.note}</Typography>}</>) },
        { head: 'Used', cell: (r) => <Usage a={r} /> },
        { head: 'State', cell: (r) => <StateChip state={r.state} /> },
        { head: 'Calls', num: true, cell: (r) => count(r.calls) },
        { head: 'Stopped', num: true, cell: (r) => count(r.blockedCalls) },
        { head: 'Last call', cell: (r) => when(r.lastAt) },
        { head: '', num: true, cell: (r) => <RowActions row={r} own={ownRow(r)} onPick={(a) => onPick(r, a)} /> },
      ]}
    />
  );
}

/** Usage and limits: the period's allowances for people, channels and apps, with every change an admin can make; every member sees their own. */
export function Limits({ title }: Readonly<{ title: string }>) {
  const { org, session } = usePortal();
  const admin = useIsAdmin();
  const [tab, setTab] = useState(0);
  const [open, setOpen] = useState<Open | null>(null);
  const { data, error, reload } = useApi<LimitsOverview>(admin ? limitsPath(org.slug) : null);
  const [person, setPerson] = useOpened('person');
  const pick = (row: Allowance | null, action: Action) => setOpen({ action, row });
  // An admin cannot change their own limit; somebody who runs the platform can.
  const ownRow = (r: Allowance) => r.scope === 'person' && r.key === session.user.email.toLowerCase() && !session.user.admin;
  const table = { ownRow, onPick: pick, onOpen: (r: Allowance) => setPerson(r.key) };
  const [changes, setChanges] = useState(0);

  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Each person, channel and app has an allowance per period. The first one used up stops the next call."
        actions={admin && <Button variant="contained" size="small" onClick={() => pick(null, 'set')}>Set a limit</Button>}
      />
      <MyAllowance />
      {admin && (error ? <Problem error={error} retry={reload} /> : !data ? <Loading /> : (
        <>
          {!data.settings.enabled && <Alert severity="info">Limits are switched off in Settings: usage is counted but nobody is stopped.</Alert>}
          <BudgetCard budget={data.budget} stops={data.settings.enabled} onChanged={() => { setChanges(changes + 1); reload(); }} />
          <Figures>
            <Stat label="This period" value={data.period} hint={`Starts again ${when(data.resetsAt)}`} />
            <Stat label="Spent" value={usd(data.totals.costUsd)} hint={`${count(data.totals.calls)} calls`} />
            <Stat label="Nearly used" value={count(data.counts.near)} />
            <Stat label="Used up" value={count(data.counts.reached)} />
            <Stat label="Switched off" value={count(data.counts.blocked)} />
            <Stat label="Requests waiting" value={count(data.pendingRequests)} />
            <Stat label="Own subscriptions" value={usd(data.subscriptions.costUsd)} hint="Counted, never limited" />
          </Figures>
          <Card>
            <Tabs value={tab} onChange={(_, v: number) => setTab(v)} aria-label="Allowances">
              <Tab label={`People (${data.people.length})`} />
              <Tab label="Channels" />
              <Tab label={`Apps (${data.apps.length})`} />
            </Tabs>
            <Box sx={{ pt: 1 }}>
              {tab === 0 && (
                <>
                  <Box sx={{ maxWidth: 360, mb: 1 }}><StaffPicker label="Find a person" value={null} onChange={(m) => m && setPerson(m.email)} helperText="Anyone in the organization, also without any use yet." /></Box>
                  <AllowanceTable rows={data.people} label="People" first="Person" {...table} />
                </>
              )}
              {tab === 1 && <AllowanceTable rows={data.channels} label="Channels" first="Channel" {...table} />}
              {tab === 2 && <AllowanceTable rows={data.apps} label="Apps" first="App" {...table} />}
            </Box>
          </Card>
        </>
      ))}
      {admin && person && <PersonDrawer key={`${person}-${changes}`} email={person} onClose={() => setPerson(null)} actions={(a) => <RowActions row={a} own={ownRow(a)} onPick={(action) => pick(a, action)} />} />}
      {open && <ActionDialog open={open} onClose={() => setOpen(null)} onDone={() => { setOpen(null); setChanges(changes + 1); reload(); }} />}
    </Stack>
  );
}
