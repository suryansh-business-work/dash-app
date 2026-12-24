/** Writing to the shop, about an order or anything else: the team answers it by email. */
import { Card, Loading, t } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import { useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { Choice, Field, Row } from '../common.tsx';
import { post, useStore } from './api.ts';
import { Filled, Trap, useForm } from './forms.tsx';
import { useTitle } from './head.ts';
import { Title, To } from './parts.tsx';

function ContactForm() {
  const { api, facts, account, contact } = useStore();
  const [query] = useSearchParams();
  const about = query.get('order') ?? '';
  const [asked, setAsked] = useState({
    name: account?.name ?? contact?.name ?? '', email: account?.email ?? contact?.email ?? '', phone: '', topic: about ? 'order' : '', orderNumber: about, message: '',
  });
  const [website, setWebsite] = useState('');
  const [sent, setSent] = useState(false);
  const form = useForm();
  const part = (key: keyof typeof asked) => ({ value: asked[key], error: form.errors[key], onChange: (value: string) => setAsked((now) => ({ ...now, [key]: value })) });
  if (sent) {
    return (
      <Stack spacing={2} sx={{ maxWidth: 640, alignItems: 'flex-start' }}>
        <Title>{t('Thank you')}</Title>
        <Alert severity="success">{t('We have your question and answer it to {{value}}.', { value: asked.email.trim() })}</Alert>
        <To to="/shop">{t('Go on shopping')}</To>
      </Stack>
    );
  }
  return (
    <Box component="form" noValidate aria-label={t('Contact us')} sx={{ maxWidth: 720 }}
      onSubmit={(event) => void form.submit(async () => { await post(`${api}/questions`, { ...asked, website }); setSent(true); })(event)}>
      <Title>{t('Contact us')}</Title>
      <Card>
        <Stack spacing={1.5}>
          <Row>
            <Filled label={t('Your name')} fill="name" required {...part('name')} />
            <Filled label={t('Your email')} fill="email" type="email" required {...part('email')} />
            <Filled label={t('Your phone')} fill="tel" type="tel" {...part('phone')} />
            <Choice label={t('What is it about?')} options={facts.topics.map((o) => ({ ...o, label: t(o.label) }))} {...part('topic')} />
          </Row>
          <Field label={t('Order number')} help={t('If it is about an order, with the email you ordered with.')} {...part('orderNumber')} />
          <Field label={t('Your question')} required multiline {...part('message')} />
          <Trap value={website} onChange={setWebsite} />
          {form.problem}
          <Box><Button type="submit" variant="contained" color="inherit" disabled={form.busy}>{t('Send')}</Button></Box>
        </Stack>
      </Card>
    </Box>
  );
}

export function ContactPage() {
  useTitle(t('Contact us'));
  // The form starts with what the account knows.
  return useStore().asking ? <Loading /> : <ContactForm />;
}
