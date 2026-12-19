/**
 * A customer's own tickets, from a personal link (`/s/<token>`): the list of everything their address asked, or one
 * ticket. They read the conversation, answer it, rate it when it is done, and open a new one from the list.
 */
import { errorMessage, Form, formatDateTime, FormSubmit, FormText, request, useSchemaForm } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import List from '@mui/material/List';
import ListItem from '@mui/material/ListItem';
import ListItemButton from '@mui/material/ListItemButton';
import ListItemText from '@mui/material/ListItemText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { ByDay, Chip, Empty } from './common.tsx';
import { Bubble, RateBox, type Said } from './publicKit.tsx';
import { customerTicketSchema, replySchema } from './schemas.ts';

export type TicketLine = { id: string; ticketNo: string; subject: string | null; status: string; openedAt: string; lastMessageAt: string | null };
export type CustomerTicket = TicketLine & { messages: Said[]; mayReply: boolean; done: boolean; rating: number | null };
type Answer = { result: { ticket: CustomerTicket } };

/** Asks the link's page to do something; the answer is the ticket as it stands then. */
const ask = async (path: string, body: Record<string, unknown>) => (await request<Answer>(path, { method: 'POST', body })).result.ticket;

export function MyTickets({ path, org, email, tickets }: Readonly<{ path: string; org: string; email: string; tickets: TicketLine[] }>) {
  const [lines, setLines] = useState(tickets);
  const [open, setOpen] = useState<CustomerTicket | null>(null);
  const [starting, setStarting] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  /** Shows a ticket, and keeps its line in the list as it is now. */
  const show = (ticket: CustomerTicket) => {
    setLines((old) => (old.some((l) => l.id === ticket.id) ? old.map((l) => (l.id === ticket.id ? ticket : l)) : [ticket, ...old]));
    setOpen(ticket);
    setStarting(false);
  };
  const pick = async (id: string) => {
    setProblem(null);
    try {
      show(await ask(path, { action: 'open', ticket: id }));
    } catch (error) {
      setProblem(errorMessage(error));
    }
  };

  if (open) {
    return (
      <Stack spacing={1.5}>
        <Box><Button size="small" onClick={() => setOpen(null)}>← All my tickets</Button></Box>
        <TicketView key={open.id} path={path} ticket={open} onChange={show} />
      </Stack>
    );
  }
  return (
    <Stack spacing={2}>
      <Typography variant="subtitle1" component="p">{org}</Typography>
      <Typography variant="h5" component="h1">My tickets</Typography>
      <Typography variant="body2" color="text.secondary">Everything {email} asked us. Do not share this page&apos;s link: who has it can read your tickets.</Typography>
      {problem && <Alert severity="error">{problem}</Alert>}
      {starting ? <NewTicket path={path} onDone={show} onCancel={() => setStarting(false)} /> : <Box><Button variant="contained" color="inherit" onClick={() => setStarting(true)}>New ticket</Button></Box>}
      {lines.length === 0 ? <Empty>No tickets.</Empty> : (
        <List aria-label="My tickets">
          {lines.map((l) => (
            <ListItem key={l.id} disablePadding secondaryAction={<Chip value={l.status} />}>
              <ListItemButton onClick={() => void pick(l.id)}>
                <ListItemText primary={l.subject ?? l.ticketNo} secondary={`${l.ticketNo} · ${formatDateTime(l.lastMessageAt ?? l.openedAt)}`} />
              </ListItemButton>
            </ListItem>
          ))}
        </List>
      )}
    </Stack>
  );
}

/** One ticket from its own link. */
export function OneTicket({ path, org, ticket }: Readonly<{ path: string; org: string; ticket: CustomerTicket }>) {
  const [now, setNow] = useState(ticket);
  return (
    <Stack spacing={1.5}>
      <Typography variant="subtitle1" component="p">{org}</Typography>
      <TicketView path={path} ticket={now} onChange={setNow} />
    </Stack>
  );
}

function TicketView({ path, ticket, onChange }: Readonly<{ path: string; ticket: CustomerTicket; onChange: (ticket: CustomerTicket) => void }>) {
  const [problem, setProblem] = useState<string | null>(null);
  const [rating, setRating] = useState(false);
  const form = useSchemaForm(replySchema(), {
    defaultValues: { body: '' },
    onSubmit: async ({ body }) => {
      onChange(await ask(path, { action: 'reply', body, ticket: ticket.id }));
      form.reset();
    },
  });
  const busy = rating || form.busy;
  const rate = async (stars: number, comment: string) => {
    setProblem(null);
    setRating(true);
    try {
      onChange(await ask(path, { action: 'rate', rating: stars, comment, ticket: ticket.id }));
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setRating(false);
    }
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" spacing={1} sx={{ alignItems: 'center', flexWrap: 'wrap' }}>
        <Typography variant="h5" component="h1">{ticket.subject ?? ticket.ticketNo}</Typography>
        <Chip value={ticket.status} />
      </Stack>
      <Typography variant="body2" color="text.secondary">Ticket {ticket.ticketNo}, opened {formatDateTime(ticket.openedAt)}</Typography>
      <Stack spacing={1} aria-label="Conversation" role="log">
        <ByDay items={ticket.messages} at={(m) => m.at}>{(m) => <Bubble said={m} />}</ByDay>
      </Stack>
      {problem && <Alert severity="error">{problem}</Alert>}
      {ticket.rating !== null ? <Alert severity="success">You gave us {ticket.rating} of 5. Thank you!</Alert> : ticket.done && <RateBox busy={busy} onSend={rate} />}
      {ticket.mayReply ? (
        <Form form={form} spacing={1}>
          <FormText name="body" label="Your answer" disabled={busy} multiline minRows={3} hint={ticket.done ? 'Answering opens this ticket again.' : undefined} />
          <Box><FormSubmit busyLabel="Sending…" disabled={busy}>Send answer</FormSubmit></Box>
        </Form>
      ) : <Alert severity="info">This ticket is closed for new messages. Please open a new one.</Alert>}
    </Stack>
  );
}

function NewTicket({ path, onDone, onCancel }: Readonly<{ path: string; onDone: (ticket: CustomerTicket) => void; onCancel: () => void }>) {
  const form = useSchemaForm(customerTicketSchema, {
    defaultValues: { subject: '', description: '' },
    onSubmit: async ({ subject, description }) => onDone(await ask(path, { action: 'new', subject, message: description })),
  });
  return (
    <Form form={form} label="New ticket" spacing={1.5}>
      <FormText name="subject" label="What is it about" size="small" />
      <FormText name="description" label="Your message" size="small" multiline minRows={4} />
      <Stack direction="row" spacing={1}>
        <FormSubmit busyLabel="Sending…">Send</FormSubmit>
        <Button color="inherit" disabled={form.busy} onClick={onCancel}>Cancel</Button>
      </Stack>
    </Form>
  );
}
