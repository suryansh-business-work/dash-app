/** The page of an organization's suppliers at `/s/<org>`: they sign in with a code from an email and see what was ordered from them. */
import {
  act, ApiError, Card, ColorModeProvider, Form, formatMoney, FormSubmit, FormText, Loaded, Loading, Page, Problem, Rows, rules, send, StatusChip, ThemeToggle, ToastHost, useApi, useSchemaForm, y,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { BrowserRouter, Route, Routes, useNavigate } from 'react-router-dom';
import type { Me } from './api.ts';
import { Invoices } from './Invoices.tsx';
import { orderStatus, OrderView } from './OrderView.tsx';

/** The organization whose suppliers' page an address opens, or null for the portal itself. */
export const supplierOrgOf = (pathname: string): string | null => /^\/s\/([a-z0-9-]+)(\/|$)/.exec(pathname)?.[1] ?? null;

const emailSchema = y.object({ email: rules.email().required('Write your email address.') });
const codeSchema = y.object({ code: y.string().trim().matches(/^\d{6}$/, 'The code has 6 digits.').required() });

function Code({ api, email, onIn, onBack }: Readonly<{ api: string; email: string; onIn: () => void; onBack: () => void }>) {
  const form = useSchemaForm(codeSchema, { defaultValues: { code: '' }, onSubmit: async (v) => { await send('POST', `${api}/verify`, { ...v, email }); onIn(); } });
  return (
    <Form form={form} label="Your code">
      <Typography>{`If ${email} is invited, a code is on its way there.`}</Typography>
      <FormText name="code" label="Code" required autoComplete="one-time-code" slotProps={{ htmlInput: { inputMode: 'numeric' } }} />
      <Stack direction="row" spacing={1}>
        <FormSubmit busyLabel="Signing in…">Sign in</FormSubmit>
        <Button color="inherit" onClick={onBack}>Use another address</Button>
      </Stack>
    </Form>
  );
}

function SignIn({ api, onIn }: Readonly<{ api: string; onIn: () => void }>) {
  const [email, setEmail] = useState('');
  const form = useSchemaForm(emailSchema, { defaultValues: { email: '' }, onSubmit: async (v) => { await send('POST', `${api}/code`, v); setEmail(v.email); } });
  return (
    <Box sx={{ maxWidth: 440, width: '100%', mx: 'auto' }}>
      <Card title="Sign in as a supplier">
        {email ? <Code api={api} email={email} onIn={onIn} onBack={() => setEmail('')} /> : (
          <Form form={form} label="Sign in">
            <FormText name="email" label="Email" type="email" required autoComplete="email" hint="The address your customer invited." />
            <Box><FormSubmit busyLabel="Sending…">Send me a code</FormSubmit></Box>
          </Form>
        )}
      </Card>
    </Box>
  );
}

function Home({ api, me }: Readonly<{ api: string; me: Me }>) {
  const navigate = useNavigate();
  return (
    <Page title={me.supplier} description="Open an order to confirm it or to send an invoice for it.">
      <Card title="Orders">
        <Rows
          label="Orders" empty="Nothing was ordered yet." rows={me.orders} id={(o) => o.id} onOpen={(o) => void navigate(`/orders/${o.id}`)}
          columns={[
            { label: 'Number', cell: (o) => o.number }, { label: 'Status', cell: (o) => <StatusChip {...orderStatus(o)} /> }, { label: 'Wanted on', cell: (o) => o.expectedOn },
            { label: 'Total', cell: (o) => formatMoney(o.total, o.currency), end: true },
          ]}
        />
      </Card>
      <Card title="Your invoices"><Invoices api={api} invoices={me.invoices} /></Card>
    </Page>
  );
}

function Inside({ api }: Readonly<{ api: string }>) {
  const state = useApi<Me>(`${api}/me`);
  const { error, reload } = state;
  if (error instanceof ApiError && error.status === 401) return <SignIn api={api} onIn={reload} />;
  return (
    <Loaded state={state}>
      {(me) => (
        <>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', justifyContent: 'flex-end' }}>
            <Typography variant="body2" color="text.secondary">{me.email}</Typography>
            <Button color="inherit" onClick={() => void act(() => send('POST', `${api}/logout`), 'You are signed out.').then(reload)}>Sign out</Button>
          </Stack>
          <Routes>
            <Route path="/orders/:id" element={<OrderView api={api} onChange={reload} />} />
            <Route path="*" element={<Home api={api} me={me} />} />
          </Routes>
        </>
      )}
    </Loaded>
  );
}

function Business({ org }: Readonly<{ org: string }>) {
  const api = `/api/public/inventory/${org}`;
  const { data, error, reload } = useApi<{ name: string }>(api);
  if (error instanceof ApiError && error.status === 404) return <Alert severity="info">This page is not open.</Alert>;
  if (error) return <Problem error={error} retry={reload} />;
  if (!data) return <Loading />;
  return (
    <>
      <Stack component="header" direction="row" sx={{ alignItems: 'center' }}>
        <Typography component="p" sx={{ fontWeight: 700, flexGrow: 1, overflowWrap: 'anywhere' }}>{data.name}</Typography>
        <ThemeToggle />
      </Stack>
      <Stack component="main" spacing={2}><Inside api={api} /></Stack>
    </>
  );
}

export const SupplierApp = ({ org }: Readonly<{ org: string }>) => (
  <ColorModeProvider>
    <BrowserRouter basename={`/s/${org}`}>
      <Box sx={{ minHeight: '100vh', maxWidth: 960, mx: 'auto', px: 2, py: 2, bgcolor: 'background.default', color: 'text.primary', display: 'flex', flexDirection: 'column', gap: 2 }}><Business org={org} /></Box>
    </BrowserRouter>
    <ToastHost />
  </ColorModeProvider>
);
