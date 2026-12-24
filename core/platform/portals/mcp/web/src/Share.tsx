/**
 * `/share/<code>`: the page of somebody outside, who was sent a link. It says who shared the connector, in which
 * organization, which tools it can use, whether it may change data and when it ends. Nothing works before they allow it.
 */
import { errorMessage, formatDateTime, KeyValues, Loading, t, useApi } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { decideShare, type Allowed, type Offer, type Share } from './api.ts';
import { AccessChip, CopyText, KindChip } from './parts.tsx';

/** What a link that cannot be answered any more says. */
const OVER: Partial<Record<Share['status'], string>> = {
  active: 'This connector was allowed already. If you lost its address, ask the person who shared it for a new link.',
  declined: 'This connector was not allowed. Ask the person who shared it for a new link if you changed your mind.',
  expired: 'This link has run out. Ask the person who shared it for a new one.',
  revoked: 'The person who shared this stopped it. Ask them for a new link.',
};

function Answered({ offer, allowed }: Readonly<{ offer: Offer; allowed: Allowed }>) {
  if (!allowed.url) return <Alert severity="info">{t('Nothing was allowed. The link no longer works.')}</Alert>;
  return (
    <Stack spacing={1.5}>
      <Typography variant="h1">{t('“{{name}}” is allowed', { name: offer.name })}</Typography>
      <Alert severity="warning">{t('Copy the address now. It is shown only this once, and anyone who has it can use the connector.')}</Alert>
      <CopyText label={t('Address')} text={allowed.url} />
      <Typography variant="body2" color="text.secondary">
        {t('In your AI app, add a custom connector (a remote MCP server) and paste this address. It needs no other sign-in. It works until {{date}}.', { date: allowed.expiresAt ? formatDateTime(allowed.expiresAt) : '' })}
      </Typography>
    </Stack>
  );
}

function Ask({ code, offer }: Readonly<{ code: string; offer: Offer }>) {
  const [allowed, setAllowed] = useState<Allowed | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const answer = async (allow: boolean) => {
    setBusy(true);
    setProblem('');
    try {
      setAllowed(await decideShare({ code, allow }));
    } catch (e) {
      setProblem(errorMessage(e));
      setBusy(false);
    }
  };
  if (allowed) return <Answered offer={offer} allowed={allowed} />;
  const over = OVER[offer.status];
  const who = offer.by.name && offer.by.name !== offer.by.email ? `${offer.by.name} (${offer.by.email})` : offer.by.email;
  return (
    <Stack spacing={2}>
      <div>
        <Typography variant="h1">{t('{{who}} shared “{{name}}” with you', { who: offer.by.name || offer.by.email, name: offer.name })}</Typography>
        {offer.portal.summary && <Typography variant="body2" color="text.secondary">{offer.portal.summary}</Typography>}
      </div>
      <KeyValues items={[
        [t('Shared by'), who],
        [t('Organization'), offer.org],
        [t('Portal'), offer.portal.name ?? offer.portal.id],
        [t('Made for'), offer.partner],
        [t('May'), <AccessChip key="may" access={offer.access} />],
        [t('Works for'), t('{{days}} days from the day you allow it', { days: offer.days })],
        ...(offer.offerEndsAt ? [[t('This link works until'), formatDateTime(offer.offerEndsAt)] as [string, string]] : []),
      ]} />
      <div>
        <Typography variant="h2">{t('It can use these tools')}</Typography>
        <Box component="ul" sx={{ mt: 0.5, mb: 0, pl: 2.5 }}>
          {offer.tools.map((tool) => (
            <Typography component="li" variant="body2" key={tool.name}>
              <strong>{tool.name}</strong> <KindChip kind={tool.kind} /> {tool.about}
            </Typography>
          ))}
        </Box>
      </div>
      <Typography variant="body2" color="text.secondary">
        {t('The tools work as {{who}}, in {{org}} only. Nothing else of {{org}} is open to your AI app. {{who}} can stop it at any time, and every use is written in a log.', { who: offer.by.name || offer.by.email, org: offer.org })}
      </Typography>
      {over && <Alert severity="info">{t(over)}</Alert>}
      {problem && <Alert severity="error">{problem}</Alert>}
      <Stack direction="row" spacing={1} sx={{ justifyContent: 'flex-end' }}>
        <Button color="inherit" disabled={busy || Boolean(over)} onClick={() => void answer(false)}>{t('Do not allow')}</Button>
        <Button variant="contained" color="inherit" disabled={busy || Boolean(over)} onClick={() => void answer(true)}>{t('Allow')}</Button>
      </Stack>
    </Stack>
  );
}

export function ShareOffer({ code }: Readonly<{ code: string }>) {
  const offer = useApi<Offer>(`/api/shared/offer?code=${encodeURIComponent(code)}`);
  return (
    <Box sx={{ minHeight: '100vh', bgcolor: 'background.default', py: { xs: 2, sm: 6 }, px: 2 }}>
      <Paper variant="outlined" component="main" sx={{ maxWidth: 600, mx: 'auto', p: { xs: 2, sm: 4 } }}>
        {offer.loading && <Loading />}
        {!offer.loading && offer.error && (
          <Stack spacing={2}>
            <Typography variant="h1">{t('This link does not work')}</Typography>
            <Alert severity="error">{offer.error.message}</Alert>
          </Stack>
        )}
        {offer.data && <Ask code={code} offer={offer.data} />}
      </Paper>
    </Box>
  );
}
