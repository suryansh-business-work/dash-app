import { Box, Button, Stack, Typography } from '@mui/material';
import { yupResolver } from '@hookform/resolvers/yup';
import { useCallback, useEffect, useState } from 'react';
import { useForm } from 'react-hook-form';
import type { Message } from '../../shared/api.ts';
import { forms } from '../../shared/commands.ts';
import { t } from '../../shared/texts.ts';
import { useApp, useCall, useLoad } from '../bridge.tsx';
import { momentOf } from '../format.ts';
import { Field, useSubmit } from '../kit/form.tsx';
import { Empty, ErrorLine, Loading, Page, Section } from '../kit/layout.tsx';
import { NoticeList } from './NoticeList.tsx';

/** The conversation with the people who manage the person's time. */
export function Messages() {
  const { unread } = useApp();
  const call = useCall();
  // `unread` changes when something new came: then the list is loaded again.
  const list = useLoad(useCallback(() => call('messages.list'), [call]), unread);
  const newest = Math.max(0, ...(list.data?.messages ?? []).map(({ at }) => at));
  const unseen = list.data?.unread ?? 0;
  useEffect(() => {
    if (unseen > 0) void call('messages.read', { upTo: newest }).catch(() => {});
  }, [call, unseen, newest]);
  return (
    <Page title={t('nav.messages')} text={t('messages.text')}>
      <Section title={t('messages.list')}>
        <Stack spacing={3}>
          <Loading from={list}>{({ messages }) => (messages.length > 0 ? <Conversation messages={messages} /> : <Empty text={t('messages.none')} />)}</Loading>
          <Write onSent={list.reload} />
        </Stack>
      </Section>
      <NoticeList />
    </Page>
  );
}

function Conversation({ messages }: Readonly<{ messages: readonly Message[] }>) {
  const zone = useApp().account!.person.timeZone;
  return (
    <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 1.5 }}>
      {messages.toSorted((a, b) => a.at - b.at).map(({ id, at, from, name, text }) => {
        const own = from === 'me';
        return (
          <Box component="li" key={id} sx={{ justifySelf: own ? 'end' : 'start', maxWidth: 'min(100%, 560px)', bgcolor: own ? 'action.selected' : 'background.default', borderRadius: 1, p: 1.5 }}>
            <Typography variant="body2" sx={{ color: 'text.secondary' }}>{own ? t('messages.me') : name} · {momentOf(at, zone)}</Typography>
            <Typography sx={{ whiteSpace: 'pre-line' }}>{text}</Typography>
          </Box>
        );
      })}
    </Box>
  );
}

function Write({ onSent }: Readonly<{ onSent: () => void }>) {
  const call = useCall();
  /** One id for one message: a second try after a lost answer does not send it twice. */
  const [id, setId] = useState(() => crypto.randomUUID());
  const form = useForm({ resolver: yupResolver(forms.message()), defaultValues: { text: '' }, mode: 'onTouched' });
  const { onSubmit, error, busy } = useSubmit(form, async ({ text }) => {
    await call('messages.send', { id, text });
    setId(crypto.randomUUID());
    form.reset();
    onSent();
  });
  return (
    <Stack component="form" noValidate spacing={1.5} onSubmit={(event) => void onSubmit(event)}>
      <Field form={form} name="text" label={t('messages.write')} multiline minRows={2} maxRows={8} />
      <ErrorLine text={error} />
      <Box><Button type="submit" variant="contained" loading={busy}>{t('messages.send')}</Button></Box>
    </Stack>
  );
}
