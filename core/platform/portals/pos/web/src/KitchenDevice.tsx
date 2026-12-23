/**
 * A kitchen display without sign-in (`/kitchen`): it pairs once with the one-time code from Devices, keeps its token on
 * the screen, and shows the tickets of its station. A revoked device is asked to pair again.
 */
import { ColorModeProvider, Form, FormSubmit, FormText, useSchemaForm, usePolling, y, type InferType } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useState } from 'react';
import type { Board as BoardData } from './api.ts';
import { Board } from './Kitchen.tsx';

const KEY = 'pos.kitchen';
type Paired = { org: string; token: string; name: string };

/** Whether a path opens the kitchen display. */
export const isKitchen = (pathname: string): boolean => /^\/kitchen\/?$/.test(pathname);

export const pairSchema = y.object({
  org: y.string().trim().required('Enter the short name of your organization.').matches(/^[a-z0-9-]+$/, 'Use the short name from the address, like acme.'),
  code: y.string().trim().required('Enter the code.').matches(/^\d{8}$/, 'The code is 8 digits.'),
});

/** A call of a paired device; it fails with the server's own words. */
async function call<T>(org: string, path: string, token: string, method: 'GET' | 'POST' = 'GET', body?: unknown): Promise<T> {
  const res = await fetch(`/api/public/pos/${encodeURIComponent(org)}/${path}`, {
    method, headers: { accept: 'application/json', 'content-type': 'application/json', 'x-pos-device': token }, body: body === undefined ? undefined : JSON.stringify(body),
  });
  const data = await res.json().catch(() => ({})) as { error?: string };
  if (!res.ok) throw Object.assign(new Error(data.error ?? 'This did not work. Please try again.'), { status: res.status });
  return data as T;
}

function Pair({ onPaired }: Readonly<{ onPaired: (p: Paired) => void }>) {
  const form = useSchemaForm(pairSchema, {
    defaultValues: { org: '', code: '' },
    onSubmit: async (v: InferType<typeof pairSchema>) => {
      const made = await call<{ token: string; name: string }>(v.org, 'pair', '', 'POST', { code: v.code });
      onPaired({ org: v.org, token: made.token, name: made.name });
    },
  });
  return (
    <Form form={form} label="Pair this screen">
      <Typography variant="h5">Pair this kitchen screen</Typography>
      <Typography color="text.secondary">Under Devices, pair a device that works as a kitchen display and type its code here.</Typography>
      <FormText name="org" label="Organization" required hint="The short name in your address, like acme" />
      <FormText name="code" label="Code" required />
      <Box><FormSubmit>Pair</FormSubmit></Box>
    </Form>
  );
}

function Screen({ paired, onForget }: Readonly<{ paired: Paired; onForget: () => void }>) {
  const [station, setStation] = useState('');
  const [board, setBoard] = useState<BoardData | null>(null);
  const [problem, setProblem] = useState('');
  const load = useCallback(async () => {
    try {
      setBoard(await call<BoardData>(paired.org, `device/kitchen?station=${encodeURIComponent(station)}`, paired.token));
      setProblem('');
    } catch (e) {
      if ((e as { status?: number }).status === 401) onForget();
      else setProblem((e as Error).message);
    }
  }, [paired, station, onForget]);
  usePolling(load, { intervalMs: 10_000, immediate: true });
  const act = async (id: string, what: 'bump' | 'recall') => {
    try {
      await call(paired.org, `device/tickets/${id}/${what}`, paired.token, 'POST', {});
      await load();
    } catch (e) {
      setProblem((e as Error).message);
    }
  };
  return (
    <Stack spacing={2}>
      <Stack direction="row" sx={{ justifyContent: 'space-between', alignItems: 'center' }}>
        <Typography variant="h5">{paired.name}</Typography>
        <Button color="inherit" onClick={onForget}>Unpair</Button>
      </Stack>
      {problem && <Alert severity="warning">{problem}</Alert>}
      {board && <Board board={board} act={act} station={station} choose={board.device?.station ? undefined : setStation} />}
    </Stack>
  );
}

export function KitchenDevice() {
  const [paired, setPaired] = useState<Paired | null>(() => JSON.parse(localStorage.getItem(KEY) ?? 'null') as Paired | null);
  const keep = (p: Paired) => { localStorage.setItem(KEY, JSON.stringify(p)); setPaired(p); };
  const forget = useCallback(() => { localStorage.removeItem(KEY); setPaired(null); }, []);
  return (
    <ColorModeProvider>
      <Box sx={{ minHeight: '100vh', bgcolor: 'background.default', p: 2 }}>
        <Paper variant="outlined" component="main" sx={{ maxWidth: 1400, mx: 'auto', p: { xs: 2, sm: 3 } }}>
          {paired ? <Screen paired={paired} onForget={forget} /> : <Pair onPaired={keep} />}
        </Paper>
      </Box>
    </ColorModeProvider>
  );
}
