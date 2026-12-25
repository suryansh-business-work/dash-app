/** Forms of the shop page: sending one, how many of something, and what the cart costs now. */
import { ApiError, errorMessage, t, useApi, useDebounced } from '@dashapp/platform-ui';
import Add from '@mui/icons-material/Add';
import Remove from '@mui/icons-material/Remove';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import IconButton from '@mui/material/IconButton';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { post, useStore, type Quote } from './api.ts';

/** Sends a form: whether it is on its way, the fields that were wrong, and what went wrong besides them. */
export function useForm() {
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [message, setMessage] = useState('');
  const submit = (work: () => Promise<unknown>) => async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setErrors({});
    setMessage('');
    try {
      await work();
    } catch (error) {
      const fields = error instanceof ApiError ? error.fields : {};
      setErrors(fields);
      setMessage(errorMessage(error));
    }
    setBusy(false);
  };
  const problem: ReactNode = message && <Alert severity="error" sx={{ mt: 1 }}>{message}</Alert>;
  const clear = () => { setErrors({}); setMessage(''); };
  return { busy, errors, problem, submit, clear };
}

type FilledProps = Readonly<{ label: string; fill: string; value: string; onChange: (value: string) => void; error?: string; help?: string; required?: boolean; type?: string; disabled?: boolean }>;
/** A field a browser can fill in. */
export function Filled({ label, fill, value, onChange, error, help, required, type, disabled }: FilledProps) {
  return (
    <TextField label={label} value={value} onChange={(e) => onChange(e.target.value)} error={!!error} helperText={error ?? help} required={required} type={type} disabled={disabled}
      size="small" fullWidth autoComplete={fill} />
  );
}

/** How many: typed, or one more or less. */
export function Quantity({ label, value, most, least = 1, onChange }: Readonly<{ label: string; value: number; most: number; least?: number; onChange: (value: number) => void }>) {
  const [typed, setTyped] = useState(String(value));
  useEffect(() => setTyped(String(value)), [value]);
  const set = (next: number) => onChange(Math.max(least, Math.min(most, next)));
  const leave = () => {
    const next = Number.parseInt(typed, 10);
    setTyped(String(value));
    if (!Number.isNaN(next)) set(next);
  };
  return (
    <Stack direction="row" role="group" aria-label={label} sx={{ alignItems: 'center' }}>
      <IconButton aria-label={t('Fewer: {{label}}', { label })} disabled={value <= least} onClick={() => set(value - 1)}><Remove fontSize="small" /></IconButton>
      <TextField size="small" value={typed} onChange={(e) => setTyped(e.target.value)} onBlur={leave} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); leave(); } }}
        sx={{ width: 64 }} slotProps={{ htmlInput: { 'aria-label': label, inputMode: 'numeric', style: { textAlign: 'center' } } }} />
      <IconButton aria-label={t('More: {{label}}', { label })} disabled={value >= most} onClick={() => set(value + 1)}><Add fontSize="small" /></IconButton>
    </Stack>
  );
}

/** Asks again every few seconds while `on`, and never before the last answer is there. */
export function useAgain(on: boolean, ask: () => Promise<unknown>): void {
  const latest = useRef(ask);
  latest.current = ask;
  const [round, setRound] = useState(0);
  useEffect(() => {
    if (!on) return undefined;
    const timer = setTimeout(() => void latest.current().then(() => setRound((n) => n + 1)), 3000);
    return () => clearTimeout(timer);
  }, [on, round]);
}

/** Something of the account; whoever is not signed in any more sees the sign-in again. */
export function useMine<T>(path: string) {
  const { api, setAccount } = useStore();
  const state = useApi<T>(`${api}/account/${path}`);
  const ended = state.error instanceof ApiError && state.error.status === 401;
  useEffect(() => { if (ended) setAccount(null); }, [ended]);
  return state;
}

/** Lets the shop keep the cart of `email` (the signed-in shopper's, or one typed at the checkout) for a reminder. What goes wrong does not matter to anybody. */
export function useKeepCart(email: string): void {
  const { api, cart, facts } = useStore();
  const body = useDebounced(facts.cartsOn && /^\S+@\S+\.\S+$/.test(email.trim()) ? JSON.stringify({ email: email.trim(), lines: cart }) : '', 1500);
  useEffect(() => { if (body) post(`${api}/cart/keep`, JSON.parse(body)).catch(() => undefined); }, [api, body]);
}

/** What the server says the cart costs now, with whatever else (address, payment) is known. Keeps the last answer while it asks again. */
export function useQuote(more: Record<string, unknown> = {}) {
  const { api, cart, coupon, subscription } = useStore();
  const wanted = JSON.stringify({ lines: cart, coupon, ...(subscription && { subscription }), ...more });
  const body = useDebounced(wanted, 300);
  const [answer, setAnswer] = useState<{ body: string; quote: Quote | null; error: Error | null; tick: number } | null>(null);
  const [tick, setTick] = useState(0);
  const empty = cart.length === 0;
  useEffect(() => {
    if (empty) return undefined;
    let current = true;
    // An older question may be answered after a newer one.
    const tell = (quote: Quote | null, error: Error | null) => { if (current) setAnswer((now) => ({ body, quote: quote ?? now?.quote ?? null, error, tick })); };
    post<Quote>(`${api}/cart`, JSON.parse(body)).then((quote) => tell(quote, null), (error: Error) => tell(null, error));
    return () => { current = false; };
  }, [api, body, empty, tick]);
  return { quote: answer?.quote ?? null, error: answer?.error ?? null, fresh: !answer?.error && answer?.body === wanted && answer.tick === tick, reload: () => setTick((n) => n + 1) };
}

/** A field people never see: whatever fills it in is a robot. */
export function Trap({ value, onChange }: Readonly<{ value: string; onChange: (value: string) => void }>) {
  return (
    <Box aria-hidden sx={{ position: 'absolute', left: -9999 }}>
      <label>Website<input tabIndex={-1} autoComplete="off" value={value} onChange={(e) => onChange(e.target.value)} /></label>
    </Box>
  );
}
