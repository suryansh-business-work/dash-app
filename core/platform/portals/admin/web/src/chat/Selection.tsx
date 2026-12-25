/** Several messages at once: copy their words, forward them, take them back. */
import { errorMessage, FormAutocomplete, FormDialog, formatDateTime, notifyError, notifySuccess, t, tn, useConfirm, usePortal, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { chatApi, inShort, type Message, nameOf, type Overview, type Person, post, titleOf } from './api.ts';

/** How many messages the server takes at once, and to how many places. */
export const MOST_CHOSEN = 50;
const MOST_PLACES = 10;
const NOBODY = 'Choose a conversation or a person';
const forwardSchema = y.object({
  to: y.array(y.string().required()).required(NOBODY).min(1, NOBODY).max(MOST_PLACES, `Choose at most ${MOST_PLACES}`),
});

/** The words of one message, or of several with who wrote them and when. */
export function wordsOf(messages: Message[], people: Person[]): string {
  if (messages.length === 1) return inShort(messages[0]!);
  return messages.map((m) => `[${formatDateTime(m.at)}] ${nameOf(people, m.from)}: ${inShort(m)}`).join('\n');
}

export async function copyText(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    notifySuccess(t('Copied.'));
  } catch {
    notifyError(t('Copying was blocked by the browser.'));
  }
}

/** Where the messages go: conversations, and people one has none with yet. */
export function ForwardDialog({ messages, data, onClose, onDone }: Readonly<{ messages: Message[]; data: Overview; onClose: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const open = data.threads.filter((x) => !x.archived);
  const known = new Set(open.filter((x) => x.kind === 'direct').map((x) => x.with));
  const options = [
    ...open.map((x) => ({ value: `thread:${x.id}`, label: titleOf(x, data.people) })),
    ...data.people.filter((p) => p.email !== data.me && !known.has(p.email)).map((p) => ({ value: `person:${p.email}`, label: nameOf(data.people, p.email) })),
  ];
  const form = useSchemaForm(forwardSchema, {
    defaultValues: { to: [] as string[] },
    onSubmit: async ({ to }) => {
      const of = (kind: string) => to.filter((x) => x.startsWith(kind)).map((x) => x.slice(kind.length));
      await post(chatApi(org.slug, '/messages/forward'), { messages: messages.map((m) => m.id), threads: of('thread:'), people: of('person:') });
      notifySuccess(t('Forwarded.'));
      onDone();
    },
  });
  return (
    <FormDialog title={tn(messages.length, 'Forward the message', 'Forward {{count}} messages')} submitLabel={t('Forward')} form={form} onClose={onClose}>
      <Typography variant="body2" color="text.secondary" sx={{ overflowWrap: 'anywhere' }}>{messages.map(inShort).join(' · ').slice(0, 160)}</Typography>
      <FormAutocomplete name="to" label={t('To')} required multiple options={options} hint={t('Conversations and people, at most {{n}}.', { n: MOST_PLACES })} />
    </FormDialog>
  );
}

/** What can be done with the chosen messages. */
export const copyWords = (messages: Message[], people: Person[]) => copyText(wordsOf(messages, people));

export function SelectionBar({ messages, data, onForward, onDone }: Readonly<{ messages: Message[]; data: Overview; onForward: () => void; onDone: () => void }>) {
  const { org } = usePortal();
  const confirm = useConfirm();
  const none = messages.length === 0;
  const mayTakeBack = messages.every((m) => m.from === data.me || data.manages);
  const takeBack = async () => {
    if (!(await confirm({ title: tn(messages.length, 'Take this message back?', 'Take {{count}} messages back?'), confirmLabel: t('Take back'), destructive: true }))) return;
    try {
      await post(chatApi(org.slug, '/messages/take-back'), { messages: messages.map((m) => m.id) });
      onDone();
    } catch (e) {
      notifyError(errorMessage(e));
    }
  };
  return (
    <Stack direction="row" role="toolbar" aria-label={t('Chosen messages')} sx={{ flexWrap: 'wrap', gap: 0.5, alignItems: 'center', p: 1, borderRadius: 1, bgcolor: 'action.selected' }}>
      <Typography variant="body2" sx={{ flex: 1, minWidth: 80 }}>{t('{{n}} chosen', { n: messages.length })}</Typography>
      <Button size="small" disabled={none} onClick={() => void copyWords(messages, data.people).then(onDone)}>{t('Copy')}</Button>
      <Button size="small" disabled={none} onClick={onForward}>{t('Forward')}</Button>
      <Button size="small" color="error" disabled={none || !mayTakeBack} onClick={() => void takeBack()}>{t('Take back')}</Button>
      <Button size="small" color="inherit" onClick={onDone}>{t('Done')}</Button>
    </Stack>
  );
}
