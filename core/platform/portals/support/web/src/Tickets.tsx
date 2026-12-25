/**
 * Tickets: the queue as a table (any column's filter and sort, urgent first, many tickets changed at once), a new
 * ticket, and one ticket's page (`?ticket=<id>`): the conversation with files, replies and internal notes, status,
 * priority, category and assignee, the first-reply time, escalating it, reopening within the window, the customer's rating and
 * history, and the transcript. Both keep themselves up to date, and a ticket given to you says so with a sound.
 */
import {
  type BulkAction, Card, type ColumnFilter, type DataColumn, errorMessage, type FileValue, Form, formatDateTime, FormDialog, FormNumber, FormSelect, FormStaff, FormSubmit, FormText, KeyValues,
  notify, notifySuccess, type PortalRecord, SectionHeader, StaffPicker, type TableSelection, useApi, useChoices, useOrgStream, usePortal, useSchemaForm, MoreFields, t,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import ToggleButton from '@mui/material/ToggleButton';
import ToggleButtonGroup from '@mui/material/ToggleButtonGroup';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  askApproval, changeTickets, draftReply, escalateTicket, linkPayment, num, openTicket, rateTicket, ratingLink, reopenTicket, replyToTicket, setTicketStatus, str, takeBackApproval, ticketPath, triageTicket, type Draft, type TicketChange, type TicketDetail,
} from './api.ts';
import { CannedPicker } from './CannedReplies.tsx';
import { Attach, ByDay, CHANNELS, Chip, Empty, filesOf, FormRich, labelOf, Loading, Message, PRIORITIES, Problem, RESOLUTIONS, SelectField, SLA_TEXT, TICKET_STATUSES, useParam, wasRead, withWords } from './common.tsx';
import { CustomerCard, CustomerPicker } from './Customers.tsx';
import { chime, useLiveReload } from './live.ts';
import { QueueTable, sayDone, type Cells } from './QueueTable.tsx';
import { approvalSchema, changeSchema, feedbackSchema, paymentSchema, reasonSchema, richReplySchema, ticketSchema, whySchema } from './schemas.ts';
import { TranscriptMenu } from './Transcript.tsx';

export function Tickets({ title }: Readonly<{ title: string }>) {
  const [open, setOpen] = useParam('ticket');
  useOrgStream({
    'support.assigned': (data) => {
      const a = data as { ticketNo: string; subject: string; by: string };
      notify(`${a.by} gave you ticket ${a.ticketNo}: ${a.subject}`);
      chime();
    },
    'support.escalated': (data) => {
      const a = data as { ticketNo: string; subject: string; by: string };
      notify(`${a.by} escalated your ticket ${a.ticketNo}: ${a.subject}`);
      chime();
    },
  });
  if (open) return <TicketPage key={open} id={open} onBack={() => setOpen(null)} />;
  return <TicketQueue title={title} onOpen={setOpen} />;
}

const SHOWN = ['ticketNo', 'subject', 'customer', 'channel', 'priority', 'status', 'assignee', 'lastMessageAt', 'createdAt'];
const CELLS: Cells = {
  customer: (t) => str(t.values.customer) || str(t.values.email) || '—',
  priority: (t) => <Chip value={t.values.priority} />,
  status: (t) => <Chip value={t.values.status} />,
  assignee: (t) => str(t.values.assignee) || 'Unassigned',
};

/** Where a ticket stands against its time to resolve: the server works it out, so it cannot be sorted by. */
const MORE: DataColumn<PortalRecord>[] = [{
  field: 'resolution', header: 'Time to resolve', type: 'enum', sortable: false, options: RESOLUTIONS, value: (t) => t.values.resolution, render: (t) => <Chip value={t.values.resolution} />,
}];

const tickets = (n: number) => `${n} ${n === 1 ? 'ticket' : 'tickets'}`;

function TicketQueue({ title, onOpen }: Readonly<{ title: string; onOpen: (id: string) => void }>) {
  const { org, session } = usePortal();
  const [mine, setMine] = useState(false);
  const [urgentFirst, setUrgentFirst] = useState(false);
  const [creating, setCreating] = useState(false);
  const [changing, setChanging] = useState<TableSelection<PortalRecord> | null>(null);
  const reload = useRef<(() => void) | null>(null);
  const me = session.user.email;

  const change = useCallback(async (selection: TableSelection<PortalRecord>, to: TicketChange) => {
    sayDone(await changeTickets(org.slug, selection, to, urgentFirst), (n) => `${tickets(n)} changed`);
    reload.current?.();
  }, [org.slug, urgentFirst]);
  const actions = useMemo<BulkAction<PortalRecord>[]>(() => [
    { id: 'change', label: 'Change…', keepSelection: true, run: setChanging },
    { id: 'mine', label: 'Assign to me', confirm: (n) => `Assign ${tickets(n)} to you?`, run: (s) => change(s, { assignee: me }) },
  ], [change, me]);

  const filters: ColumnFilter[] = mine ? [{ field: 'assignee', op: 'eq', value: me }] : [];
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title}
        description="Every customer conversation, with its first-reply time."
        actions={<Button variant="contained" color="inherit" onClick={() => setCreating(true)}>New ticket</Button>}
      />
      <QueueTable
        module="tickets"
        ariaLabel="Tickets"
        shown={SHOWN}
        cells={CELLS}
        more={MORE}
        createdLabel="Opened"
        statuses={TICKET_STATUSES}
        filters={filters}
        urgentFirst={urgentFirst}
        onOpen={onOpen}
        emptyText="No tickets match."
        searchPlaceholder="Subject, customer or email"
        bulkActions={actions}
        reloadRef={reload}
        extra={
          <>
            <ToggleButtonGroup size="small" exclusive value={mine ? 'mine' : 'all'} onChange={(_, v: string | null) => v && setMine(v === 'mine')} aria-label="Whose tickets">
              <ToggleButton value="all">All</ToggleButton>
              <ToggleButton value="mine">Assigned to me</ToggleButton>
            </ToggleButtonGroup>
            <FormControlLabel control={<Switch checked={urgentFirst} onChange={(e) => setUrgentFirst(e.target.checked)} />} label="Urgent and overdue first" />
          </>
        }
      />
      {changing && (
        <ChangeDialog
          selection={changing}
          onClose={() => setChanging(null)}
          onSubmit={async (to) => {
            await change(changing, to);
            setChanging(null);
          }}
        />
      )}
      {creating && (
        <NewTicketDialog
          onClose={() => setCreating(false)}
          onDone={(id) => {
            setCreating(false);
            onOpen(id);
          }}
        />
      )}
    </Stack>
  );
}

/** One change for every chosen ticket. Each customer and new assignee is told as if it was done on the ticket's page. */
function ChangeDialog({ selection, onClose, onSubmit }: Readonly<{ selection: TableSelection<PortalRecord>; onClose: () => void; onSubmit: (change: TicketChange) => Promise<void> }>) {
  const form = useSchemaForm(changeSchema, {
    defaultValues: { status: '', priority: '', assignee: '' },
    onSubmit: (change) => onSubmit(Object.fromEntries(Object.entries(change).filter(([, value]) => value))),
  });
  return (
    <FormDialog form={form} title={`Change ${tickets(selection.count)}`} description="Customers are told when their ticket is resolved or closed." submitLabel="Change" disabled={!form.changed} onClose={onClose}>
      <FormSelect name="status" label="Status" size="small" options={TICKET_STATUSES} none="Leave as it is" />
      <FormSelect name="priority" label="Priority" size="small" options={PRIORITIES} none="Leave as it is" />
      <FormStaff name="assignee" label="Assign to" hint="Leave empty to keep each one." />
    </FormDialog>
  );
}

export function NewTicketDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const categories = useChoices('tickets', 'category');
  const form = useSchemaForm(ticketSchema, {
    defaultValues: {
      subject: '', customer: '', email: '', phone: '', channel: 'email', category: categories.initial('question'), priority: 'medium', description: '', assignee: '', attachments: [] as FileValue[],
    },
    onSubmit: async ({ description, ...values }) => onDone((await openTicket(org.slug, { ...values, descriptionHtml: description })).ticket.id),
  });
  return (
    <FormDialog form={form} title="New ticket" submitLabel="Open ticket" onClose={onClose}>
      <FormText name="subject" label="Subject" size="small" />
      <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
        <FormSelect name="category" label="Category" size="small" options={categories.offered(form.watch('category'))} />
        <FormSelect name="priority" label="Priority" size="small" options={PRIORITIES} />
      </Stack>
      <FormRich name="description" label="Message" />
      <Attach module="ticket-replies" />
      <MoreFields title={t('Customer')} defaultExpanded>
        <Stack spacing={2.5}>
          <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1.5}>
            <CustomerPicker />
            <FormText name="email" label="Customer email" size="small" />
            <FormText name="phone" label="Phone" size="small" />
          </Stack>
        </Stack>
      </MoreFields>
      <MoreFields title={t('More options')}>
        <Stack spacing={2.5}>
          <FormSelect name="channel" label="Channel" size="small" options={CHANNELS} />
          <FormStaff name="assignee" label="Assign to" hint="Leave empty to keep it in the queue." />
        </Stack>
      </MoreFields>
    </FormDialog>
  );
}

const isDone = (status: string) => status === 'resolved' || status === 'closed';

export function TicketPage({ id, onBack }: Readonly<{ id: string; onBack: () => void }>) {
  const { org, session } = usePortal();
  const categories = useChoices('tickets', 'category');
  const loaded = useApi<TicketDetail>(ticketPath(org.slug, id));
  const [fresh, setFresh] = useState<TicketDetail | null>(null);
  const [mode, setMode] = useState<'agent' | 'note'>('agent');
  const [problem, setProblem] = useState<string | null>(null);
  const [acting, setActing] = useState(false);
  const [drafted, setDrafted] = useState<Draft['sources'] | null>(null);
  const [dialog, setDialog] = useState<'reopen' | 'escalate' | 'feedback' | 'approval' | null>(null);
  const form = useSchemaForm(richReplySchema, {
    defaultValues: { body: '', attachments: [] as FileValue[] },
    onSubmit: async ({ body, attachments }) => {
      setFresh(await replyToTicket(org.slug, id, { bodyHtml: body, attachments, role: mode }));
      form.reset();
      setDrafted(null);
    },
  });
  const busy = acting || form.busy;
  useLiveReload(['tickets', 'ticket-replies'], loaded.reload, (e) => e.module === 'ticket-replies' || e.id === id);
  useEffect(() => setFresh(null), [loaded.data]);

  const data = fresh ?? loaded.data;
  if (!data) return loaded.error && !loaded.loading ? <Problem error={loaded.error} retry={loaded.reload} /> : <Loading />;
  const t = data.ticket;
  const v = t.values;
  const status = str(v.status);

  const work = async (run: () => Promise<void>) => {
    setProblem(null);
    setActing(true);
    try {
      await run();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setActing(false);
    }
  };
  const act = (run: () => Promise<TicketDetail>) => work(async () => setFresh(await run()));

  const copyLink = async () => {
    try {
      const { url } = await ratingLink(org.slug, id);
      await navigator.clipboard.writeText(url);
      notifySuccess('The rating link is copied. The customer can use it once.');
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };

  /** Puts words after what stands in the reply box, for the agent to change and send. */
  const add = (words: string) => form.setValue('body', withWords(form.getValues('body'), words), { shouldDirty: true });
  const suggest = () => work(async () => {
    const { reply, sources } = await draftReply(org.slug, id);
    add(reply);
    setDrafted(sources);
  });

  const who = (r: PortalRecord) => str(r.values.author) || 'Someone';
  const kindOf = (r: PortalRecord) => {
    const role = str(r.values.role);
    return role === 'note' ? 'note' : role === 'system' ? 'system' : role === 'customer' ? 'theirs' : 'mine';
  };

  return (
    <Stack spacing={2}>
      <Box>
        <Button size="small" onClick={onBack}>← All tickets</Button>
      </Box>
      <SectionHeader
        title={`${data.ticketNo} · ${str(v.subject)}`}
        description={SLA_TEXT[data.sla.state]}
        actions={
          <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
            <TranscriptMenu path={ticketPath(org.slug, id)} email={str(v.email)} />
            {!isDone(status) && <Button color="inherit" onClick={() => setDialog('escalate')}>Escalate</Button>}
            {isDone(status) && !data.reopen.expired && <Button color="inherit" onClick={() => setDialog('reopen')}>Reopen</Button>}
            {isDone(status) && num(v.rating) === null && <Button color="inherit" onClick={() => setDialog('feedback')}>Record rating</Button>}
            {isDone(status) && num(v.rating) === null && <Button color="inherit" onClick={() => void copyLink()}>Copy rating link</Button>}
          </Stack>
        }
      />
      {problem && <Alert severity="error">{problem}</Alert>}
      <Box sx={{ display: 'grid', gap: 2, gridTemplateColumns: { xs: '1fr', md: '2fr 1fr' }, alignItems: 'start' }}>
        <Card title="Conversation">
          <Stack spacing={1} sx={{ mb: 2 }}>
            {data.replies.length === 0 ? <Empty>No messages yet.</Empty> : <ByDay items={data.replies} at={(r) => r.createdAt}>{(r) => (
              <Message who={who(r)} when={formatDateTime(r.createdAt)} body={str(r.values.body)} html={str(r.values.bodyHtml)} kind={kindOf(r)} files={filesOf(r.values.attachments)} read={str(r.values.role) === 'agent' && wasRead(r.createdAt, v.customerReadAt)} />
            )}</ByDay>}
          </Stack>
          <Form form={form} spacing={1}>
            <ToggleButtonGroup size="small" exclusive disabled={busy} value={mode} onChange={(_, m: 'agent' | 'note' | null) => m && setMode(m)} aria-label="Reply or note">
              <ToggleButton value="agent">Reply to customer</ToggleButton>
              <ToggleButton value="note">Internal note</ToggleButton>
            </ToggleButtonGroup>
            <FormRich
              name="body"
              label={mode === 'agent' ? 'Reply' : 'Note'}
              disabled={busy}
              hint={mode === 'note' ? 'Only your team sees notes.' : str(v.email) ? `Emailed to ${str(v.email)}.` : 'The customer has no email on file.'}
            />
            <Attach module="ticket-replies" />
            <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap', alignItems: 'center' }}>
              <FormSubmit busyLabel={mode === 'agent' ? 'Send reply' : 'Add note'} disabled={busy}>{mode === 'agent' ? 'Send reply' : 'Add note'}</FormSubmit>
              <CannedPicker disabled={busy} onPick={add} />
              {mode === 'agent' && <Button size="small" color="inherit" disabled={busy} onClick={() => void suggest()}>Suggest a reply</Button>}
            </Stack>
            <Typography variant="caption" color="text.secondary" role="status">
              {drafted && `AI wrote this draft. Read it before you send it. ${drafted.length ? `It used: ${drafted.map((s) => s.title).join(', ')}.` : 'It found no help article that fits.'}`}
            </Typography>
          </Form>
        </Card>
        <Stack spacing={2}>
          <Card title="Ticket">
            <Stack spacing={1.5}>
              <SelectField label="Status" value={status} options={TICKET_STATUSES} disabled={busy} onChange={(s) => void act(() => setTicketStatus(org.slug, id, s))} />
              <SelectField label="Priority" value={str(v.priority)} options={PRIORITIES} disabled={busy} onChange={(p) => void act(() => triageTicket(org.slug, id, { priority: p }))} />
              <SelectField label="Category" value={str(v.category)} options={categories.offered(str(v.category))} disabled={busy} onChange={(c) => void act(() => triageTicket(org.slug, id, { category: c }))} />
              <StaffPicker label="Assignee" value={str(v.assignee) || null} disabled={busy} onChange={(m) => void act(() => triageTicket(org.slug, id, { assignee: m?.email ?? '' }))} />
              {str(v.assignee) !== session.user.email && (
                <Button size="small" disabled={busy} onClick={() => void act(() => triageTicket(org.slug, id, { assignee: session.user.email }))}>Assign to me</Button>
              )}
            </Stack>
          </Card>
          <PaymentCard key={str(v.paymentRef)} ticket={t} busy={busy} onSave={(reference) => act(() => linkPayment(org.slug, id, reference))} />
          <ApprovalCard ticket={t} busy={busy} onAsk={() => setDialog('approval')} onTakeBack={() => void act(() => takeBackApproval(org.slug, id))} />
          <Card title="Details">
            <KeyValues
              columns={1}
              items={[
                ['Customer', str(v.customer) || '—'],
                ['Email', str(v.email) || '—'],
                ['Phone', str(v.phone) || '—'],
                ['Channel', labelOf(CHANNELS, v.channel)],
                ['Opened', formatDateTime(t.createdAt)],
                ['First reply due', data.sla.dueAt ? formatDateTime(data.sla.dueAt) : '—'],
                ['First replied', data.sla.firstResponseAt ? formatDateTime(data.sla.firstResponseAt) : 'Not yet'],
                ['Response time', <Chip key="sla" value={data.sla.state} />],
                ['Resolve by', data.resolve.dueAt ? formatDateTime(data.resolve.dueAt) : '—'],
                ['Time to resolve', <Chip key="resolve" value={data.resolve.state} />],
                ['Escalated', num(v.escalation) === null ? 'No' : `Level ${num(v.escalation)}, ${formatDateTime(str(v.escalatedAt))}`],
                ['Reopened', String(num(v.reopenCount) ?? 0)],
                ['Rating', num(v.rating) === null ? '—' : `${num(v.rating)}/5${str(v.feedback) ? ` · ${str(v.feedback)}` : ''}`],
                ...(data.reopen.deadline ? [['Can reopen until', formatDateTime(data.reopen.deadline)] as [string, string]] : []),
              ]}
            />
          </Card>
          <CustomerCard email={str(v.email)} phone={str(v.phone)} ticket={id} />
        </Stack>
      </Box>
      {dialog === 'reopen' && <ReopenDialog onClose={() => setDialog(null)} onSubmit={async (reason) => { setFresh(await reopenTicket(org.slug, id, reason)); setDialog(null); }} />}
      {dialog === 'escalate' && <EscalateDialog onClose={() => setDialog(null)} onSubmit={async (reason) => { setFresh(await escalateTicket(org.slug, id, reason)); setDialog(null); }} />}
      {dialog === 'feedback' && <FeedbackDialog onClose={() => setDialog(null)} onSubmit={async (b) => { setFresh(await rateTicket(org.slug, id, b)); setDialog(null); }} />}
      {dialog === 'approval' && <ApprovalDialog onClose={() => setDialog(null)} onSubmit={async (b) => { setFresh(await askApproval(org.slug, id, b)); setDialog(null); }} />}
      {data.reopen.expired && <Typography variant="body2" color="text.secondary">The {data.reopen.days}-day reopen window has passed: a new message needs a new ticket.</Typography>}
    </Stack>
  );
}

/** The payment, refund or order a ticket is about. Finance and the shop keep its status, and a finished refund resolves the ticket. */
function PaymentCard({ ticket, busy, onSave }: Readonly<{ ticket: PortalRecord; busy: boolean; onSave: (reference: string) => Promise<void> }>) {
  const kept = str(ticket.values.paymentRef);
  const status = str(ticket.values.paymentStatus);
  const form = useSchemaForm(paymentSchema, { defaultValues: { reference: kept }, onSubmit: ({ reference }) => onSave(reference) });
  const typed = form.watch('reference').trim();
  return (
    <Card title="Payment" action={kept ? <Chip value={status || 'Not heard yet'} /> : undefined}>
      <Form form={form} spacing={1}>
        <FormText
          name="reference"
          label="Payment, refund or order"
          disabled={busy}
          size="small"
          slotProps={{ htmlInput: { maxLength: 120 } }}
          hint="Its reference. The customer hears when a refund is done, and the ticket is resolved."
        />
        {typed !== kept && <Box><Button type="submit" size="small" disabled={busy}>{typed ? 'Follow this payment' : 'Take it off'}</Button></Box>}
      </Form>
    </Card>
  );
}

/** A yes the agent needs from an owner or admin. They answer in Admin; the answer shows here and in the conversation. */
function ApprovalCard({ ticket, busy, onAsk, onTakeBack }: Readonly<{ ticket: PortalRecord; busy: boolean; onAsk: () => void; onTakeBack: () => void }>) {
  const state = str(ticket.values.approval);
  const waits = state === 'pending';
  return (
    <Card title="Approval" action={state ? <Chip value={state} /> : undefined}>
      <Stack spacing={1} sx={{ alignItems: 'flex-start' }}>
        <Typography variant="body2" color={state ? undefined : 'text.secondary'}>
          {state ? str(ticket.values.approvalFor) : 'For a refund, a discount or an exception you may not give alone.'}
        </Typography>
        <Button size="small" disabled={busy} onClick={waits ? onTakeBack : onAsk}>{waits ? 'Take it back' : state ? 'Ask again' : 'Ask for a yes'}</Button>
      </Stack>
    </Card>
  );
}

const APPROVALS = [
  { value: 'refund', label: 'Refund' },
  { value: 'expense', label: 'Expense' },
  { value: 'change', label: 'Change' },
  { value: 'other', label: 'Something else' },
];

function ApprovalDialog({ onClose, onSubmit }: Readonly<{ onClose: () => void; onSubmit: (b: { kind: string; what: string; why: string }) => Promise<void> }>) {
  const form = useSchemaForm(approvalSchema, { defaultValues: { kind: 'refund', what: '', why: '' }, onSubmit });
  return (
    <FormDialog form={form} title="Ask for a yes" description="Owners and admins see it in Admin, under Approvals. The customer sees nothing of it." submitLabel="Ask" onClose={onClose}>
      <FormSelect name="kind" label="Kind" size="small" options={APPROVALS} />
      <FormText name="what" label="What should be allowed" size="small" placeholder="Refund the second payment" />
      <FormText name="why" label="Why" size="small" multiline minRows={3} />
    </FormDialog>
  );
}

export function ReopenDialog({ onClose, onSubmit, title = 'Reopen ticket' }: Readonly<{ onClose: () => void; onSubmit: (reason: string) => Promise<void>; title?: string }>) {
  const form = useSchemaForm(reasonSchema, { defaultValues: { reason: '' }, onSubmit: (values) => onSubmit(values.reason) });
  return (
    <FormDialog form={form} title={title} submitLabel="Reopen" onClose={onClose}>
      <FormText name="reason" label="Reason" size="small" multiline minRows={2} hint="Shown in the conversation." />
    </FormDialog>
  );
}

function EscalateDialog({ onClose, onSubmit }: Readonly<{ onClose: () => void; onSubmit: (reason: string) => Promise<void> }>) {
  const form = useSchemaForm(whySchema, { defaultValues: { reason: '' }, onSubmit: (values) => onSubmit(values.reason) });
  return (
    <FormDialog form={form} title="Escalate ticket" description="Its priority goes one step up, with the times that go with it. Whoever has the ticket is told; the customer is not." submitLabel="Escalate" onClose={onClose}>
      <FormText name="reason" label="Reason" size="small" multiline minRows={2} hint="Kept as an internal note." />
    </FormDialog>
  );
}

function FeedbackDialog({ onClose, onSubmit }: Readonly<{ onClose: () => void; onSubmit: (b: { rating: number; comment: string }) => Promise<void> }>) {
  const form = useSchemaForm(feedbackSchema('Rating must be 1-5'), { defaultValues: { rating: '', comment: '' }, onSubmit });
  return (
    <FormDialog form={form} title="Customer rating" description="What the customer said when asked how we did." onClose={onClose}>
      <FormNumber name="rating" label="Rating (1-5)" size="small" />
      <FormText name="comment" label="Comment" size="small" multiline minRows={2} />
    </FormDialog>
  );
}
