/** At the door without a ticket: the booking is found by name, a short code goes to its email or phone, and whoever can tell it goes in. */
import { Card, Form, FormNumber, FormSubmit, FormText, msg, notifySuccess, request, rules, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import type { Found, LetIn } from './api.ts';
import { act, Line, Lines, send, useDesk, when } from './common.tsx';

type Sent = { ticket: string; to: string[]; of: Found };

function TellCode({ sent, event, onIn, onOther }: Readonly<{ sent: Sent; event: string; onIn: (one: LetIn) => void; onOther: () => void }>) {
  const { api } = useDesk('check-in');
  const left = sent.of.of - sent.of.came;
  const form = useSchemaForm(y.object({ code: y.string().trim().required('Enter the code they got.'), people: rules.whole(1, left) }), {
    defaultValues: { code: '', people: '1' },
    onSubmit: async (told) => onIn(await send<LetIn>('POST', api('check-in/enter'), { ...told, ticket: sent.ticket, event })),
  });
  return (
    <Form form={form} label={`Code of ${sent.of.name}`}>
      <Typography>We sent a code to {sent.to.join(' and ')}. Ask {sent.of.name} for it. It works once, for 10 minutes.</Typography>
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'flex-start' }}>
        <FormText name="code" label="Code they got" autoComplete="off" autoFocus slotProps={{ htmlInput: { inputMode: 'numeric' } }} sx={{ maxWidth: 200 }} />
        {left > 1 && <FormNumber name="people" label="How many go in" />}
      </Stack>
      <Stack direction="row" sx={{ gap: 1 }}>
        <FormSubmit busyLabel="Checking…">Let in</FormSubmit>
        <Button color="inherit" onClick={onOther}>Somebody else</Button>
      </Stack>
    </Form>
  );
}

const reach = (b: Found): string => {
  if (b.came >= b.of) return 'everybody is here';
  return b.to.join(' or ') || 'no email or phone';
};

export function NoTicket({ event, onIn }: Readonly<{ event: string; onIn: (one: LetIn) => void }>) {
  const { api } = useDesk('check-in');
  const [found, setFound] = useState<Found[] | null>(null);
  const [sent, setSent] = useState<Sent | null>(null);
  const form = useSchemaForm(y.object({ q: y.string().trim().min(2, msg('Write at least 2 letters.')).required('Write at least 2 letters.') }), {
    defaultValues: { q: '' },
    onSubmit: async ({ q }) => setFound((await request<{ bookings: Found[] }>(api('check-in/find', { q, event }))).bookings),
  });
  const sendCode = (of: Found) => void act(async () => setSent({ of, ...await send<{ ticket: string; to: string[] }>('POST', api('check-in/code'), { booking: of.id }) }), 'The code is on its way.');
  const over = () => { setSent(null); setFound(null); form.reset(); };
  return (
    <Card title="No ticket?">
      <Stack spacing={2}>
        {sent
          ? <TellCode sent={sent} event={event} onOther={over} onIn={(one) => { over(); notifySuccess(`${one.name} can go in.`); onIn(one); }} />
          : (
            <Form form={form} label="Find a booking">
              <Stack direction="row" sx={{ gap: 1, alignItems: 'flex-start', flexWrap: 'wrap' }}>
                <FormText name="q" label="Name, email, phone or booking number" autoComplete="off" sx={{ flex: '1 1 220px', maxWidth: 420 }} />
                <FormSubmit busyLabel="Looking…">Find</FormSubmit>
              </Stack>
            </Form>
          )}
        {found && !sent && (
          <Lines title="Bookings around now" empty="Nobody was found among today's bookings.">
            {found.map((b) => (
              <Line
                key={b.id} main={b.name} detail={[b.number, b.what, when(b.startsAt, b.timeZone), `${b.came} of ${b.of} are here`, reach(b)].join(' · ')}
                end={b.to.length > 0 && b.came < b.of && <Button color="inherit" variant="outlined" aria-label={`Send a code to ${b.name}`} onClick={() => sendCode(b)}>Send a code</Button>}
              />
            ))}
          </Lines>
        )}
      </Stack>
    </Card>
  );
}
