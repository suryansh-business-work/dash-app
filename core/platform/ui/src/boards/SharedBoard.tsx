import Tv from '@mui/icons-material/Tv';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import CircularProgress from '@mui/material/CircularProgress';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { useSearchParams } from 'react-router-dom';
import { ApiError, errorMessage, request } from '../api.ts';
import { brandName, useBrand } from '../brand/brand.ts';
import { BrandLogo } from '../brand/BrandLogo.tsx';
import { KpiTiles } from '../charts/KpiTiles.tsx';
import { ChartGrid } from '../charts/SpecChart.tsx';
import { usePolling } from '../feedback/usePolling.ts';
import { Form, FormSubmit } from '../forms/Form.tsx';
import { FormPassword } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { msg, t } from '../i18n/texts.ts';
import { Footer } from '../shell/Footer.tsx';
import { y } from '../yup.ts';
import { sharedAsk, sharedPath, type SharedAnswer } from './api.ts';
import { BoardScreen, BoardStatus } from './BoardScreen.tsx';

const PASSWORD = y.object({ password: y.string().required(msg('Enter the password.')) });
const LOCKED = 423;
/** The link ended, was revoked, or never was. Any other failure of a page that is open is a lost connection. */
const ENDS = [404, 410];

function Message({ children }: Readonly<{ children: ReactNode }>) {
  return (
    <Box component="main" sx={{ minHeight: '100dvh', display: 'grid', placeItems: 'center', p: 2 }}>
      <Paper variant="outlined" sx={{ p: 3, maxWidth: 440, width: '100%' }}>{children}</Paper>
    </Box>
  );
}

function AskPassword({ open }: Readonly<{ open: (password: string) => Promise<void> }>) {
  const form = useSchemaForm(PASSWORD, { defaultValues: { password: '' }, onSubmit: ({ password }) => open(password) });
  return (
    <Message>
      <Typography variant="h1" sx={{ mb: 1 }}>{t('This dashboard has a password')}</Typography>
      <Typography variant="body2" color="text.secondary" sx={{ mb: 2 }}>{t('Ask the person who sent you the link for it.')}</Typography>
      <Form form={form} label={t('Password')}>
        <FormPassword name="password" label={t('Password')} autoComplete="current-password" required />
        <FormSubmit>{t('Open')}</FormSubmit>
      </Form>
    </Message>
  );
}

/** `/shared/:token`: one dashboard for anyone who has the link, kept fresh. `?tv` shows it on one screen. */
export function SharedBoard({ token }: Readonly<{ token: string }>) {
  const [board, setBoard] = useState<SharedAnswer | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [query, setQuery] = useSearchParams();
  const opened = useRef(false);
  const pass = board?.pass;

  const load = useCallback(async (ask: Parameters<typeof sharedAsk>[0]) => {
    setBoard(await request<SharedAnswer>(sharedPath(token), { method: 'POST', body: sharedAsk(ask) }));
    setError(null);
  }, [token]);

  useEffect(() => {
    // Once, also where React mounts twice: how often a link is opened is counted.
    if (opened.current) return;
    opened.current = true;
    load({}).catch(setError);
  }, [load]);
  usePolling(() => load({ pass, again: true }).catch(setError), { intervalMs: (board?.every ?? 60) * 1000, enabled: board !== null, whileHidden: true });

  useBrand(board?.org.brand ?? null);
  useEffect(() => {
    const tag = document.createElement('meta');
    tag.name = 'robots';
    tag.content = 'noindex';
    document.head.append(tag);
    return () => tag.remove();
  }, []);
  const title = board && `${board.name} · ${brandName(board.org)}`;
  useEffect(() => {
    if (title) document.title = title;
  }, [title]);

  const status = error instanceof ApiError ? error.status : 0;
  if (status === LOCKED) return <AskPassword open={(password) => load({ password })} />;
  if (ENDS.includes(status)) {
    return (
      <Message>
        <Typography variant="h1" sx={{ mb: 1 }}>{t('This link does not work any more')}</Typography>
        <Typography variant="body2" color="text.secondary">{t('It ended or was revoked. Ask the person who sent it for a new one.')}</Typography>
      </Message>
    );
  }
  if (!board) {
    return (
      <Message>
        {error ? (
          <>
            <Typography variant="h1" sx={{ mb: 1 }}>{t('The dashboard could not be opened')}</Typography>
            <Typography variant="body2" color="text.secondary">{errorMessage(error)}</Typography>
            <Button sx={{ mt: 2 }} variant="contained" onClick={() => void load({}).catch(setError)}>{t('Try again')}</Button>
          </>
        ) : <Stack sx={{ alignItems: 'center' }}><CircularProgress size={24} aria-label={t('Loading')} /></Stack>}
      </Message>
    );
  }

  const org = { ...board.org, logo: null };
  const stale = error !== null;
  if (query.has('tv')) return <BoardScreen org={org} board={board} stale={stale} onLeave={() => setQuery({})} />;
  return (
    <Box sx={{ minHeight: '100dvh', display: 'flex', flexDirection: 'column' }}>
      <Stack component="main" spacing={3} sx={{ flexGrow: 1, p: { xs: 2, md: 4 }, width: '100%', maxWidth: 1600, mx: 'auto' }}>
        <Stack direction="row" sx={{ alignItems: 'center', flexWrap: 'wrap', columnGap: 2, rowGap: 1 }}>
          <BrandLogo org={org} />
          <Box sx={{ flexGrow: 1 }}>
            <Typography variant="h1">{board.name}</Typography>
            <Typography variant="body2" color="text.secondary">{brandName(org)}</Typography>
          </Box>
          <BoardStatus board={board} stale={stale} />
          <Button color="inherit" variant="outlined" startIcon={<Tv />} onClick={() => setQuery({ tv: '1' })}>{t('TV view')}</Button>
        </Stack>
        {board.kpis.length > 0 && <KpiTiles kpis={board.kpis} />}
        <ChartGrid charts={board.charts} />
      </Stack>
      <Footer brand={org.brand} />
    </Box>
  );
}
