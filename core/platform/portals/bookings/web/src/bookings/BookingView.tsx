/** One booking: who, when, tickets, money, the conversation and what happened, with everything the team can do about it. */
import {
  Card, DetailHero, DetailPage, DownloadButton, Empty, Form, FormSubmit, FormText, KeyValues, ScrollBox, StatTile, rules, useApi, useChoices, useConfirm, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Table from '@mui/material/Table';
import TableBody from '@mui/material/TableBody';
import TableCell from '@mui/material/TableCell';
import TableHead from '@mui/material/TableHead';
import TableRow from '@mui/material/TableRow';
import Typography from '@mui/material/Typography';
import { useState, type ReactNode } from 'react';
import type { Booking, Claim } from '../api.ts';
import { act, Choice, free, Line, Lines, money, people, send, span, useDesk, when, longDay } from '../common.tsx';
import { BookingMeetings } from '../meetings/Meetings.tsx';
import { AskRefund, CancelBooking, ConfirmUpi, DecideResult, DeclineRequest, EditBooking, MoneyDialog, MoveBooking, RejectUpi, type DialogProps } from './BookingDialogs.tsx';

type Values = {
  number: string; name: string; what: string; kind: string; status: string; payment: string; startsAt: string; endsAt: string; timeZone: string; guests: number; price: number; discount: number; coupon?: string;
  paid: number; refunded: number; refundDue: number; email: string; phone?: string; note?: string; teamNote?: string; channel?: string; cancelReason?: string; cancelNote?: string; event?: string; ticketType?: string;
  tax?: number; taxRate?: number;
};
export const valuesOf = (b: Booking) => b.record.values as unknown as Values;

const DIALOGS = {
  move: MoveBooking, cancel: CancelBooking, edit: EditBooking, ask: AskRefund, decide: DecideResult, arrived: ConfirmUpi, missing: RejectUpi,
  decline: ({ b, ...rest }: DialogProps) => <DeclineRequest {...rest} id={b.record.id} />,
  pay: (p: DialogProps) => <MoneyDialog {...p} back={false} />, refund: (p: DialogProps) => <MoneyDialog {...p} back />,
};

type Show = (what: keyof typeof DIALOGS) => void;
type Take = (step: string, body: object, done: string) => void;

function Guests({ b, take }: Readonly<{ b: Booking; take: Take }>) {
  const { status } = valuesOf(b);
  const sure = status === 'confirmed' || status === 'completed' || status === 'no-show';
  return (
    <Card title="People and tickets">
      <ScrollBox label="People and tickets">
        <Table aria-label="People and tickets">
          <TableHead><TableRow><TableCell>Name</TableCell><TableCell>Ticket</TableCell><TableCell>Came</TableCell></TableRow></TableHead>
          <TableBody>
            {b.guests.map((g, i) => {
              const name = g.name || `Person ${i + 1}`;
              return (
                <TableRow key={g.code}>
                  <TableCell sx={{ overflowWrap: 'anywhere' }}>{name}</TableCell>
                  <TableCell sx={{ fontFamily: 'monospace', whiteSpace: 'nowrap' }}>{g.code}</TableCell>
                  <TableCell>
                    <Switch checked={!!g.came} disabled={!sure} slotProps={{ input: { 'aria-label': `${name} came` } }} onChange={(e) => take('came', { guest: i, came: e.target.checked }, 'Saved.')} />
                  </TableCell>
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
      </ScrollBox>
    </Card>
  );
}

function Talk({ b, onDone }: Readonly<{ b: Booking; onDone: (b: Booking) => void }>) {
  const { api } = useDesk();
  const { timeZone } = valuesOf(b);
  const form = useSchemaForm(y.object({ text: rules.text(2000).required('Write something first.') }), {
    defaultValues: { text: '' },
    onSubmit: async (body) => {
      onDone(await send<Booking>('POST', api(`bookings/${b.record.id}/say`), body));
      form.reset();
    },
  });
  return (
    <Card title="Messages">
      <Stack spacing={2}>
        {b.talk.length === 0 && <Empty>Nothing was written yet. The visitor gets what you write by email and can answer from their link.</Empty>}
        <Stack component="ol" aria-label="Messages" spacing={1.5} sx={{ listStyle: 'none', m: 0, p: 0 }}>
          {b.talk.map((m) => (
            <Box component="li" key={m.at + m.text} sx={{ alignSelf: m.from === 'team' ? 'flex-end' : 'flex-start', maxWidth: '85%', p: 1.5, borderRadius: 1, bgcolor: 'action.hover' }}>
              <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{m.text}</Typography>
              <Typography variant="caption" color="text.secondary">{m.name}, {when(m.at, timeZone)}</Typography>
            </Box>
          ))}
        </Stack>
        <Form form={form} label="Write to the visitor">
          <FormText name="text" label="Message" multiline minRows={2} required />
          <div><FormSubmit busyLabel="Sending…">Send</FormSubmit></div>
        </Form>
      </Stack>
    </Card>
  );
}

function Details({ b }: Readonly<{ b: Booking }>) {
  const v = valuesOf(b);
  const reason = useChoices('bookings', 'cancelReason');
  const { open } = useDesk();
  return (
    <Stack spacing={2}>
      <Card title="Details">
        <KeyValues items={[
          ['What', v.event ? <Link component="button" onClick={() => open('events', `/${v.event}`)}>{v.what}</Link> : v.what], ['When', `${longDay(v.startsAt, v.timeZone)}, ${span(v.startsAt, v.endsAt, v.timeZone)} (${v.timeZone})`],
          ['Ticket', v.ticketType], ['Place', b.place], ['With', b.crew.join(', ')], ['Email', <Link key="mail" href={`mailto:${v.email}`}>{v.email}</Link>], ['Phone', v.phone && <Link href={`tel:${v.phone}`}>{v.phone}</Link>],
          ['Join online', b.link && <Link key="link" href={b.link} target="_blank" rel="noopener noreferrer">{b.link}</Link>],
          ['Booked by', b.partner], ['Guests who get the invite', b.invites.join(', ')], ['Note', v.note], ['Note of the team', v.teamNote], ...b.answers.map((a): [string, ReactNode] => [a.question, a.answer]),
          ...(v.status === 'cancelled' ? [['Why it was cancelled', [v.cancelReason && reason.label(v.cancelReason), v.cancelNote].filter(Boolean).join('. ')] as [string, ReactNode]] : []),
        ]} />
      </Card>
      {b.outcome && (
        <Card title="Result">
          <Stack spacing={1} sx={{ alignItems: 'flex-start' }}>
            <Choice module="outcomes" field="result" value={b.outcome.result} />
            {b.outcome.note && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{b.outcome.note}</Typography>}
            <Typography variant="caption" color="text.secondary">{b.outcome.by}, {when(b.outcome.at, v.timeZone)}</Typography>
          </Stack>
        </Card>
      )}
      {b.rating && (
        <Card title="Rating">
          <Typography sx={{ fontWeight: 600 }}>{b.rating.stars} of 5 stars</Typography>
          {b.rating.comment && <Typography variant="body2" sx={{ whiteSpace: 'pre-line', overflowWrap: 'anywhere' }}>{b.rating.comment}</Typography>}
          <Typography variant="caption" color="text.secondary">{when(b.rating.at, v.timeZone)}</Typography>
        </Card>
      )}
      <Card title="Cancellation rules">
        <Typography variant="body2" sx={{ fontWeight: 600 }}>{b.policy.name}</Typography>
        {b.policy.lines.map((l) => <Typography key={l} variant="body2">{l}</Typography>)}
        <Typography variant="caption" color="text.secondary">{b.accepted ? `Accepted ${when(b.accepted, v.timeZone)}` : 'Booked by the team'}</Typography>
      </Card>
    </Stack>
  );
}

const ASKED = { pending: 'Waiting for a yes', approved: 'Approved', denied: 'Denied', withdrawn: 'Not needed any more' };

/** A request to give money back, and what became of it. */
function Asked({ ask, zone, take }: Readonly<{ ask: NonNullable<Booking['ask']>; zone: string; take: Take }>) {
  const waits = ask.status === 'pending';
  return (
    <Card title="Request to give money back" action={waits && <Button color="inherit" variant="outlined" onClick={() => take('unask', {}, 'The request is taken back.')}>Take it back</Button>}>
      <KeyValues items={[
        ['State', ASKED[ask.status]], ['Amount', money(ask.amount)], ['Why', ask.why], ['Asked by', `${ask.by}, ${when(ask.at, zone)}`], ['Decided by', ask.decidedBy], ['Answer', ask.answer],
      ]} />
    </Card>
  );
}

const CLAIMED: Readonly<Record<Claim['status'], string>> = { waiting: 'Not checked yet', confirmed: 'It arrived', rejected: 'Not found' };

/** The UPI payments the visitor told of. The team looks in the bank account and says which are real. */
const Claims = ({ b, show }: Readonly<{ b: Booking; show: Show }>) => (
  <Lines title="UPI payments the visitor told of" empty="">
    {b.claims.map((c) => (
      <Line
        key={c.reference + c.at} main={`${money(c.amount)} · ${c.reference}`} detail={[CLAIMED[c.status], c.by, c.note, when(c.at, valuesOf(b).timeZone)].filter(Boolean).join(' · ')}
        end={c.status === 'waiting' && (
          <>
            <Button color="inherit" variant="outlined" onClick={() => show('arrived')}>It arrived</Button>
            <Button color="inherit" variant="outlined" onClick={() => show('missing')}>Not found</Button>
          </>
        )}
      />
    ))}
  </Lines>
);

function Money({ b, show, take }: Readonly<{ b: Booking; show: Show; take: Take }>) {
  const v = valuesOf(b);
  const { boss } = useDesk();
  const method = useChoices('payments', 'method');
  const button = (label: string, what: keyof typeof DIALOGS) => <Button color="inherit" variant="outlined" onClick={() => show(what)}>{label}</Button>;
  const back = boss || (b.ask?.status === 'approved' && b.ask.amount > 0);
  return (
    <Stack spacing={2}>
      <Card title="Price">
        <KeyValues columns={3} items={[
          ['Price', free(v.price)], ...(v.tax ? [['Tax in it', `${money(v.tax)} (${v.taxRate}%)`] as [string, ReactNode]] : []), ['Discount', v.discount > 0 && `${money(v.discount)} with ${v.coupon}`], ['Cleaning fee in it', b.fee > 0 && money(b.fee)], ['Price rule', b.rule], ['Paid', money(v.paid)], ['Given back', money(v.refunded)], ['To give back', money(v.refundDue)],
        ]} />
      </Card>
      {b.claims.length > 0 && <Claims b={b} show={show} />}
      <Lines
        title="Payments" empty="No money was written down yet."
        action={(
          <>
            {v.status !== 'cancelled' && b.kept < v.price && button('Payment received', 'pay')}
            {b.kept > 0 && back && button('Give money back', 'refund')}
            {b.kept > 0 && !back && b.ask?.status !== 'pending' && button('Ask to give money back', 'ask')}
          </>
        )}
      >
        {b.payments.map((p) => (
          <Line key={p.id} main={`${p.kind === 'refund' ? '−' : '+'} ${money(p.amount)}`} detail={[method.label(p.method), p.reference, p.tax > 0 && `${money(p.tax)} tax in it`, p.note, when(p.at, v.timeZone)].filter(Boolean).join(' · ')} />
        ))}
      </Lines>
      {b.ask && <Asked ask={b.ask} zone={v.timeZone} take={take} />}
    </Stack>
  );
}

function Actions({ b, show, take }: Readonly<{ b: Booking; show: Show; take: Take }>) {
  const { api } = useDesk();
  const confirm = useConfirm();
  const { status, startsAt, number } = valuesOf(b);
  const live = status === 'pending' || status === 'confirmed';
  const begun = Date.parse(startsAt) <= Date.now();
  const sure = async () => {
    if (b.waitPay && !b.waitTeam && !await confirm({ title: 'Confirm without the money?', message: `${money(b.owed)} was not paid yet.`, confirmLabel: 'Confirm' })) return;
    take('confirm', {}, b.waitTeam ? 'The request is accepted.' : 'The booking is confirmed.');
  };
  const button = (label: string, onClick: () => void) => <Button key={label} color="inherit" variant="outlined" onClick={onClick}>{label}</Button>;
  return (
    <>
      {status === 'pending' && <Button variant="contained" color="inherit" onClick={() => void sure()}>{b.waitTeam ? 'Accept' : 'Confirm'}</Button>}
      {status === 'pending' && b.waitTeam && button('Decline', () => show('decline'))}
      {live && !begun && button('Move', () => show('move'))}
      {begun && status !== 'completed' && status !== 'cancelled' && button('They came', () => take('finish', { came: true }, 'Marked as done.'))}
      {begun && status !== 'no-show' && status !== 'cancelled' && button('Did not come', () => take('finish', { came: false }, 'Marked as not come.'))}
      {begun && (status === 'confirmed' || status === 'completed') && button(b.outcome ? 'Change the result' : 'Approve or deny', () => show('decide'))}
      {button('Change', () => show('edit'))}
      {live && button('Send again', () => take('resend', {}, 'They get it again with a new link.'))}
      {(status === 'confirmed' || status === 'completed') && <DownloadButton variant="outlined" path={api(`bookings/${b.record.id}/tickets`)} fileName={`${number}.pdf`}>Tickets</DownloadButton>}
      {live && <Button color="error" variant="outlined" onClick={() => show('cancel')}>Cancel</Button>}
    </>
  );
}

export function BookingView({ id }: Readonly<{ id: string }>) {
  const { api, home } = useDesk();
  const state = useApi<Booking>(api(`bookings/${id}`));
  // What a step answered is newer than what was read when the page opened.
  const [after, setAfter] = useState<Booking | null>(null);
  const [open, setOpen] = useState<keyof typeof DIALOGS | null>(null);
  const b = after ?? state.data;
  const take = (step: string, body: object, done: string) => void act(async () => setAfter(await send<Booking>('POST', api(`bookings/${id}/${step}`), body)), done);
  if (!b) return <DetailPage backTo={home} backLabel="Bookings" hero={null} loading={!state.error} error={state.error} onRetry={state.reload} />;
  const v = valuesOf(b);
  const Dialog = open && DIALOGS[open];
  const claim = b.claims.find((c) => c.status === 'waiting');
  return (
    <>
      <DetailPage
        backTo={home} backLabel="Bookings" tabsLabel="Parts of the booking"
        hero={(
          <DetailHero
            title={v.name} subtitle={`${v.number} · ${v.what}`} chips={<><Choice value={v.status} /><Choice field="payment" value={v.payment} /></>}
            actions={<Actions b={b} show={setOpen} take={take} />}
            stats={(
              <>
                <StatTile label="When" value={when(v.startsAt, v.timeZone)} hint={v.timeZone} />
                <StatTile label="People" value={people(v.guests)} hint={`${b.guests.filter((g) => g.came).length} came`} />
                <StatTile label="Price" value={free(v.price)} hint={b.owed > 0 ? `${money(b.owed)} to pay before` : undefined} />
                {claim && <StatTile label="UPI payment to check" value={money(claim.amount)} hint="See Money" />}
                {v.refundDue > 0 && <StatTile label="To give back" value={money(v.refundDue)} />}
              </>
            )}
          />
        )}
        tabs={[
          { value: 'details', label: 'Details', content: <Details b={b} /> }, { value: 'people', label: 'People and tickets', content: <Guests b={b} take={take} /> },
          { value: 'messages', label: 'Messages', content: <Talk b={b} onDone={setAfter} /> }, { value: 'money', label: 'Money', content: <Money b={b} show={setOpen} take={take} /> },
          { value: 'notetaker', label: 'Note taker', content: <BookingMeetings b={b} /> },
          { value: 'history', label: 'History', content: <Lines title="What happened" empty="Nothing yet.">{b.log.map((l) => <Line key={l.at + l.what} main={l.what} detail={`${l.by}, ${when(l.at, v.timeZone)}`} />)}</Lines> },
        ]}
      />
      {Dialog && <Dialog b={b} onClose={() => setOpen(null)} onDone={setAfter} />}
    </>
  );
}
