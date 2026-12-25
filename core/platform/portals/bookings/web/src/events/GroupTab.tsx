/** The group chat of an event as the team sees it: writing a notice, and taking away what does not belong there. */
import { Card, Form, FormSubmit, FormText, notifySuccess, rules, StatusChip, useApi, useConfirm, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import type { TeamGroup } from '../api.ts';
import { act, Line, Lines, Loaded, send, useDesk, when } from '../common.tsx';

type Message = TeamGroup['messages'][number];

export function GroupTab({ id, zone }: Readonly<{ id: string; zone: string }>) {
  const { api, open } = useDesk('events');
  const confirm = useConfirm();
  const path = api(`events/${id}/group`);
  const state = useApi<TeamGroup>(path);
  const [after, setAfter] = useState<TeamGroup | null>(null);
  const form = useSchemaForm(y.object({ text: rules.text(2000).required('Write a message.') }), {
    defaultValues: { text: '' },
    onSubmit: async (body) => { setAfter(await send('POST', path, body)); form.reset(); notifySuccess('The notice is in the chat and on its way.'); },
  });
  const remove = async (m: Message) => {
    if (!await confirm({ title: 'Take this message away?', message: 'Nobody who booked sees it any more. Your team still does.', confirmLabel: 'Take away' })) return;
    await act(async () => setAfter(await send('POST', `${path}/${m.id}/remove`)), 'The message is gone.');
  };
  return (
    <Stack spacing={2}>
      <Card title="Write a notice">
        <Form form={form} label="Write a notice">
          <FormText name="text" label="Notice" multiline minRows={2} required hint="It stands in the chat, and everybody whose booking is sure also gets it by message, unless they muted the chat." />
          <div><FormSubmit busyLabel="Sending…">Send the notice</FormSubmit></div>
        </Form>
      </Card>
      <Loaded state={{ ...state, data: after ?? state.data }}>
        {({ messages }) => (
          <Lines title="Messages in the chat" empty="Nobody has written yet.">
            {messages.toReversed().map((m) => (
              <Line
                key={m.id} main={<span style={{ whiteSpace: 'pre-line' }}>{m.text}</span>} detail={[when(m.at, zone), m.name, m.team && m.by, m.removed && `taken away by ${m.removed}`].filter(Boolean).join(' · ')}
                end={(
                  <>
                    {m.reports > 0 && <StatusChip label={m.reports === 1 ? 'Reported' : `Reported ${m.reports} times`} tone={m.removed ? 'neutral' : 'bad'} />}
                    {m.booking && <Button color="inherit" aria-label={`Open the booking of ${m.name}`} onClick={() => open('bookings', `/${m.booking}`)}>Booking</Button>}
                    {!m.removed && <Button color="inherit" variant="outlined" aria-label={`Take away the message by ${m.name}`} onClick={() => void remove(m)}>Take away</Button>}
                  </>
                )}
              />
            ))}
          </Lines>
        )}
      </Loaded>
    </Stack>
  );
}
