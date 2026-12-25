/** The group chat of an event, for whoever holds the private link of a booking: notices of the team, and what people who booked write to each other. */
import { errorMessage, Form, FormSubmit, FormText, Loading, notifyError, notifySuccess, rules, useConfirm, useSchemaForm, y } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import FormControlLabel from '@mui/material/FormControlLabel';
import Stack from '@mui/material/Stack';
import Switch from '@mui/material/Switch';
import Typography from '@mui/material/Typography';
import { useEffect } from 'react';
import { when } from '../common.tsx';
import { useKept, useVisit, withKey, type Group, type GroupMessage } from './page.ts';
import { Block, Words } from './parts.tsx';

/** How often new messages are looked for while the page is open. */
const EVERY = 20_000;

function writer(m: GroupMessage): string {
  if (m.team) return `${m.name} (the team)`;
  return m.mine ? 'You' : m.name;
}

export function GroupChat({ secret, zone }: Readonly<{ secret: string; zone: string }>) {
  const { api } = useVisit();
  const confirm = useConfirm();
  const path = `${api}/my/group`;
  const { data, setData, problem, load } = useKept<Group>(path, secret);
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) load(); }, EVERY);
    return () => window.clearInterval(timer);
  }, [load]);
  const step = async (what: { say: string } | { report: string } | { mute: boolean }) => setData(await withKey<Group>(path, secret, what));
  const form = useSchemaForm(y.object({ text: rules.text(2000).required('Write a message.') }), {
    defaultValues: { text: '' }, onSubmit: async ({ text }) => { await step({ say: text }); form.reset(); },
  });
  const tell = (what: Parameters<typeof step>[0], done: string) => void step(what).then(() => notifySuccess(done), (error: unknown) => notifyError(errorMessage(error)));
  const report = async (m: GroupMessage) => {
    if (await confirm({ title: 'Report this message?', message: 'Our team looks at it and can take it away.', confirmLabel: 'Report' })) tell({ report: m.id }, 'Thank you. We look at it.');
  };
  return (
    <Block title="Group chat">
      <Typography variant="body2" color="text.secondary">Everybody who booked can read it.{data && ` They see you as ${data.name}, and nothing else about you.`}</Typography>
      {problem && <Alert severity="error" action={<Button color="inherit" onClick={load}>Try again</Button>}>{problem}</Alert>}
      {!data && !problem && <Loading />}
      {data && (
        <>
          {data.messages.length === 0 && <Typography>Nobody has written yet.</Typography>}
          {data.messages.length > 0 && (
            <Stack component="ul" aria-label="Messages of the group" spacing={1.5} sx={{ listStyle: 'none', m: 0, p: 0, maxHeight: 420, overflowY: 'auto' }}>
              {data.messages.map((m) => (
                <li key={m.id}>
                  <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                    <Typography variant="body2" color="text.secondary">{writer(m)}, {when(m.at, zone)}</Typography>
                    {!m.team && !m.mine && (m.reported
                      ? <Typography variant="body2" color="text.secondary">Reported</Typography>
                      : <Button size="small" color="inherit" aria-label={`Report the message by ${m.name}`} onClick={() => void report(m)}>Report</Button>)}
                  </Stack>
                  <Words>{m.text}</Words>
                </li>
              ))}
            </Stack>
          )}
          {data.open
            ? (
              <Form form={form} label="Write to the group">
                <FormText name="text" label="Message to the group" multiline minRows={2} required />
                <div><FormSubmit busyLabel="Sending…">Send to the group</FormSubmit></div>
              </Form>
            )
            : <Typography>This chat is closed now.</Typography>}
          <FormControlLabel
            control={<Switch checked={data.muted} onChange={(e) => tell({ mute: e.target.checked }, e.target.checked ? 'You get no messages about it any more.' : 'You get the notices of the team again.')} />}
            label="Mute: do not send me the notices"
          />
        </>
      )}
    </Block>
  );
}
