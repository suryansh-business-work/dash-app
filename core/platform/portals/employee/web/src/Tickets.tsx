/** The help desk: questions to IT, HR, payroll or facilities, each with its conversation. The desk and whoever a ticket was given to answer here too. */
import {
  Card, DataTable, DetailDrawer, FormAutocomplete, FormCheckbox, FormDialog, formatDateTime, FormFile, Form, FormSelect, FormSubmit, FormText, KeyValues, SectionHeader,
  StatusChip, useApi, useChoices, useParam, usePortal, UrlTabs, useSchemaForm, type DataColumn, type FileValue, type PortalRecord,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { str } from './api.ts';
import { Loaded, Said, Status, tried } from './common.tsx';
import {
  askForHelp, escalateTicket, giveTicket, replyTicket, setTicketStatus, ticketFileUrl, ticketPath, ticketsPath, type TicketMessage, type TicketPage, type Tickets as Answer,
} from './desk.ts';
import { directoryPath, type Directory } from './people.ts';
import { giveSchema, replySchema, ticketSchema, whySchema } from './peopleSchemas.ts';

const ACCEPT = ['image/*', 'application/pdf', 'text/plain', 'text/csv'];
const isOpen = (t: PortalRecord) => t.values.status === 'open' || t.values.status === 'in-progress';
type Done = Readonly<{ onClose: () => void; onDone: () => void }>;

function AskDialog({ onClose, onDone }: Readonly<{ onClose: () => void; onDone: (id: string) => void }>) {
  const { org } = usePortal();
  const topics = useChoices('tickets', 'category');
  const priorities = useChoices('tickets', 'priority');
  const form = useSchemaForm(ticketSchema, {
    defaultValues: { subject: '', category: '', priority: 'medium', description: '', files: [] as FileValue[] },
    onSubmit: async (values) => onDone((await askForHelp(org.slug, values)).ticket.id),
  });
  return (
    <FormDialog title="Ask for help" description="The help desk hears of it at once, and you follow the answer here." submitLabel="Send" busyLabel="Sending…" form={form} onClose={onClose}>
      <FormText name="subject" label="What it is about" required autoFocus />
      <FormSelect name="category" label="For" required options={topics.offered()} />
      <FormSelect name="priority" label="Priority" options={priorities.options} />
      <FormText name="description" label="What happened" required multiline minRows={4} />
      <FormFile name="files" label="Files" hint="A screenshot often helps." accept={ACCEPT} maxSizeMb={5} multiple />
    </FormDialog>
  );
}

function GiveDialog({ ticket, onClose, onDone }: Readonly<{ ticket: PortalRecord }> & Done) {
  const { org } = usePortal();
  const people = useApi<Directory>(directoryPath(org.slug));
  const form = useSchemaForm(giveSchema, {
    defaultValues: { assignee: str(ticket.values.assignee) },
    onSubmit: async ({ assignee }) => {
      await giveTicket(org.slug, ticket.id, assignee);
      onDone();
    },
  });
  const options = (people.data?.items ?? []).map((c) => ({ value: c.email, label: [c.name ?? c.email, c.jobTitle].filter(Boolean).join(', ') }));
  return (
    <FormDialog title="Who handles it" submitLabel="Save" busyLabel="Saving…" form={form} onClose={onClose}>
      <FormAutocomplete name="assignee" label="Colleague" options={options} hint="Empty gives it back to the help desk." />
    </FormDialog>
  );
}

function EscalateDialog({ ticket, onClose, onDone }: Readonly<{ ticket: PortalRecord }> & Done) {
  const { org } = usePortal();
  const form = useSchemaForm(whySchema, {
    defaultValues: { reason: '' },
    onSubmit: async ({ reason }) => {
      await escalateTicket(org.slug, ticket.id, reason);
      onDone();
    },
  });
  return (
    <FormDialog title="It cannot wait" description="Everyone on the help desk hears of it, and the ticket becomes urgent." submitLabel="Escalate" busyLabel="Sending…" form={form} onClose={onClose}>
      <FormText name="reason" label="Why" required multiline minRows={2} autoFocus />
    </FormDialog>
  );
}

function Files({ ticket, files }: Readonly<{ ticket: string; files: FileValue[] }>) {
  const { org } = usePortal();
  return files.map((f) => <Link key={f.id} variant="body2" href={ticketFileUrl(org.slug, ticket, f.id)} target="_blank" rel="noopener noreferrer">{f.name}</Link>);
}

function Message({ ticket, m }: Readonly<{ ticket: string; m: TicketMessage }>) {
  const statuses = useChoices('tickets', 'status');
  const when = `${m.name}, ${formatDateTime(m.at)}`;
  if (m.kind === 'status' || m.kind === 'handler') {
    const did = m.kind === 'status' ? `Now ${statuses.label(m.text).toLowerCase()}` : m.text ? `Given to ${m.text}` : 'Given back to the help desk';
    return <Typography variant="caption" color="text.secondary">{`${did} · ${when}`}</Typography>;
  }
  return (
    <Paper variant="outlined" sx={{ p: 1.5, bgcolor: m.mine ? 'action.hover' : undefined }}>
      <Stack spacing={0.5}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <Typography variant="caption" color="text.secondary">{when}</Typography>
          {m.kind === 'note' && <StatusChip label="Only for the help desk" />}
          {m.kind === 'escalation' && <StatusChip label="Escalated" tone="bad" />}
        </Stack>
        <Said>{m.text}</Said>
        <Files ticket={ticket} files={m.files} />
      </Stack>
    </Paper>
  );
}

const EMPTY = { text: '', files: [] as FileValue[], internal: false };

function ReplyForm({ page, onDone }: Readonly<{ page: TicketPage; onDone: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(replySchema, {
    defaultValues: EMPTY,
    onSubmit: async (values) => {
      await replyTicket(org.slug, page.ticket.id, values);
      form.reset(EMPTY);
      onDone();
    },
  });
  const internal = form.watch('internal');
  return (
    <Form form={form} label="Answer" spacing={1.5}>
      <FormText name="text" label={internal ? 'Note' : 'Your answer'} multiline minRows={3} />
      {!internal && <FormFile name="files" label="Files" accept={ACCEPT} maxSizeMb={5} multiple />}
      {page.handles && <FormCheckbox name="internal" label="A note that only the help desk sees" />}
      <div><FormSubmit busyLabel="Sending…">{internal ? 'Add note' : 'Send'}</FormSubmit></div>
    </Form>
  );
}

function Conversation({ page, onDone }: Readonly<{ page: TicketPage; onDone: () => void }>) {
  const topics = useChoices('tickets', 'category');
  const priorities = useChoices('tickets', 'priority');
  const { ticket } = page;
  const v = ticket.values;
  return (
    <Stack spacing={2}>
      {v.escalated === true && <Alert severity="warning">This cannot wait. The whole help desk was told.</Alert>}
      <KeyValues columns={3} items={[
        ['Status', <Status key="s" value={v.status} />], ['For', topics.label(v.category)], ['Priority', priorities.label(v.priority)],
        ['Asked by', str(v.employeeName)], ['Asked', formatDateTime(ticket.createdAt)], ['Handled by', str(v.assigneeName) || 'The help desk'],
      ]} />
      <Card>
        <Said>{v.description}</Said>
        <Stack spacing={0.5}><Files ticket={ticket.id} files={page.files} /></Stack>
      </Card>
      {page.messages.map((m) => <Message key={m.id} ticket={ticket.id} m={m} />)}
      {v.status === 'closed' ? <Typography variant="body2" color="text.secondary">This ticket is closed. Open it again to write more.</Typography> : <ReplyForm page={page} onDone={onDone} />}
    </Stack>
  );
}

/** The next steps of a ticket: the desk resolves, whoever asked closes, both open it again. */
function Steps({ page, onDone }: Readonly<{ page: TicketPage; onDone: () => void }>) {
  const { org } = usePortal();
  const [asking, setAsking] = useState<'give' | 'escalate' | null>(null);
  const { ticket, handles } = page;
  const open = isOpen(ticket);
  const to = (status: string, label: string) => (
    <Button color="inherit" variant="outlined" onClick={async () => { if (await tried(() => setTicketStatus(org.slug, ticket.id, status))) onDone(); }}>{label}</Button>
  );
  const Dialog = asking === 'give' ? GiveDialog : EscalateDialog;
  return (
    <>
      {open && ticket.values.escalated !== true && <Button color="inherit" onClick={() => setAsking('escalate')}>Escalate</Button>}
      {open && handles && <Button color="inherit" onClick={() => setAsking('give')}>Give to a colleague</Button>}
      {open && handles && to('resolved', 'Resolved')}
      {ticket.values.status === 'closed' ? to('open', 'Open again') : to('closed', 'Close ticket')}
      {asking && <Dialog ticket={ticket} onClose={() => setAsking(null)} onDone={() => { setAsking(null); onDone(); }} />}
    </>
  );
}

function TicketDrawer({ id, onClose, onChanged }: Readonly<{ id: string; onClose: () => void; onChanged: () => void }>) {
  const { org } = usePortal();
  const state = useApi<TicketPage>(ticketPath(org.slug, id));
  const changed = () => {
    state.reload();
    onChanged();
  };
  const v = state.data?.ticket.values ?? {};
  return (
    <DetailDrawer open onClose={onClose} title={str(v.subject) || 'Help ticket'} subtitle={str(v.number)} footer={state.data && <Steps page={state.data} onDone={changed} />}>
      <Loaded state={state}>{(page) => <Conversation page={page} onDone={changed} />}</Loaded>
    </DetailDrawer>
  );
}

function TicketTable({ label, rows, theirs, empty, onOpen }: Readonly<{ label: string; rows: PortalRecord[]; theirs: boolean; empty: string; onOpen: (id: string) => void }>) {
  const topics = useChoices('tickets', 'category');
  const statuses = useChoices('tickets', 'status');
  const priorities = useChoices('tickets', 'priority');
  const value = (key: string) => (t: PortalRecord) => str(t.values[key]);
  const columns: DataColumn<PortalRecord>[] = [
    { field: 'values.subject', header: 'Subject', hideable: false },
    { field: 'values.number', header: 'Number' },
    { field: 'values.status', header: 'Status', type: 'enum', options: statuses.options, render: (t) => <Status value={t.values.status} /> },
    { field: 'values.category', header: 'For', type: 'enum', options: topics.options },
    {
      field: 'values.priority', header: 'Priority', type: 'enum', options: priorities.options,
      render: (t) => (t.values.escalated === true ? <StatusChip label="Escalated" tone="bad" /> : priorities.label(t.values.priority)),
    },
    ...(theirs ? [{ field: 'values.employeeName', header: 'Asked by' }] : []),
    { field: 'values.assigneeName', header: 'Handled by', value: value('assigneeName') },
    { field: 'createdAt', header: 'Asked', type: 'datetime' },
  ];
  return <DataTable tableId={theirs ? 'help-handled' : 'help-mine'} ariaLabel={label} columns={columns} rows={rows} getRowId={(t) => t.id} rowLabel={value('subject')} onRowClick={(t) => onOpen(t.id)} savedViews={false} emptyText={empty} />;
}

export function Tickets({ title }: Readonly<{ title: string }>) {
  const { org } = usePortal();
  const state = useApi<Answer>(ticketsPath(org.slug));
  const [open, setOpen] = useParam('ticket');
  const [asking, setAsking] = useState(false);
  return (
    <Stack spacing={2}>
      <SectionHeader
        title={title} description="Something does not work, or you have a question: write to the help desk and follow the answer."
        actions={<Button variant="contained" color="inherit" onClick={() => setAsking(true)}>Ask for help</Button>}
      />
      <Loaded state={state}>
        {({ mine, handled, desk }) => {
          const own = <TicketTable label="My tickets" rows={mine} theirs={false} empty="You have not asked for help yet." onOpen={setOpen} />;
          if (!desk && handled.length === 0) return own;
          return (
            <UrlTabs label="Help tickets" items={[
              { value: 'mine', label: 'My tickets', content: own },
              {
                value: 'answer', label: 'To answer', count: handled.filter(isOpen).length,
                content: <TicketTable label="Tickets to answer" rows={handled} theirs empty="Nobody asked for help yet." onOpen={setOpen} />,
              },
            ]} />
          );
        }}
      </Loaded>
      {open && <TicketDrawer key={open} id={open} onClose={() => setOpen(null)} onChanged={state.reload} />}
      {asking && <AskDialog onClose={() => setAsking(false)} onDone={(id) => { setAsking(false); state.reload(); setOpen(id); }} />}
    </Stack>
  );
}
