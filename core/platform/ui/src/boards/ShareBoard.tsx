import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import DialogTitle from '@mui/material/DialogTitle';
import Stack from '@mui/material/Stack';
import { useTheme } from '@mui/material/styles';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import useMediaQuery from '@mui/material/useMediaQuery';
import { useId, useState } from 'react';
import { errorMessage, request, useApi } from '../api.ts';
import { usePortal } from '../context.ts';
import { useConfirm } from '../feedback/confirm.tsx';
import { notifyError, notifySuccess } from '../feedback/notify.tsx';
import { formatDate, formatRelative } from '../format.ts';
import { Form, FormSubmit } from '../forms/Form.tsx';
import { FormPassword, FormSelect, FormText } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { msg, t, tn } from '../i18n/texts.ts';
import { Loading, Problem, StatusChip } from '../kit/display.tsx';
import { rules, y } from '../yup.ts';
import { boardLinksPath, revokeLinkPath, type BoardLink } from './api.ts';

const DAYS = [1, 7, 30, 90, 365];
const LINK = y.object({
  label: rules.text(80).required(msg('Say what the link is for.')).min(2),
  days: rules.whole(1, 365),
  password: rules.text(200).test('long', msg('Use at least 8 characters, or leave it empty.'), (value) => !value || value.length >= 8),
});
const STATES = { active: [msg('Works'), 'good'], expired: [msg('Expired'), 'neutral'], revoked: [msg('Revoked'), 'neutral'], used: [msg('Used'), 'neutral'] } as const;

async function copy(url: string) {
  try {
    await navigator.clipboard.writeText(url);
    notifySuccess(t('Link copied'));
  } catch {
    notifyError(t('Your browser did not let the link be copied. Select it and copy it yourself.'));
  }
}

/** Makes links that open one dashboard without signing in, and shows and revokes the ones there are. */
export function ShareBoard({ id, name, onClose }: Readonly<{ id: string; name: string; onClose: () => void }>) {
  const { org } = usePortal();
  const heading = useId();
  const phone = useMediaQuery(useTheme().breakpoints.down('sm'));
  const confirm = useConfirm();
  const links = useApi<{ items: BoardLink[] }>(boardLinksPath(org.slug, id));
  const [made, setMade] = useState<BoardLink | null>(null);
  const form = useSchemaForm(LINK, {
    defaultValues: { label: '', days: '30', password: '' },
    onSubmit: async ({ password, ...link }) => {
      setMade(await request<BoardLink>(boardLinksPath(org.slug, id), { method: 'POST', body: { ...link, password: password || null } }));
      form.reset();
      links.reload();
    },
  });

  const revoke = async (link: BoardLink) => {
    const sure = await confirm({
      title: t('Revoke the link “{{label}}”?', { label: link.label }), message: t('It stops working at once, for everyone who has it. This cannot be undone.'),
      confirmLabel: t('Revoke'), destructive: true,
    });
    if (!sure) return;
    try {
      await request(revokeLinkPath(org.slug, id, link.id), { method: 'POST' });
      setMade((shown) => (shown?.id === link.id ? null : shown));
      notifySuccess(t('The link is revoked.'));
    } catch (failed) {
      notifyError(errorMessage(failed));
    }
    links.reload();
  };

  const url = made?.url;
  return (
    <Dialog open onClose={onClose} fullWidth maxWidth="sm" fullScreen={phone} aria-labelledby={heading}>
      <DialogTitle id={heading}>{t('Share “{{name}}”', { name })}</DialogTitle>
      <DialogContent>
        <Stack spacing={3}>
          <Typography variant="body2" color="text.secondary">
            {t('Anyone with the link sees the numbers and charts of this dashboard, always up to date, without signing in. They see nothing else of {{org}}. Open it on a TV to show it there.', { org: org.name })}
          </Typography>
          {url && (
            <Alert severity="success" sx={{ '& .MuiAlert-message': { flexGrow: 1, minWidth: 0 } }}>
              <Stack spacing={1.5}>
                <span>{t('The link is ready. It is shown only now, so copy it.')}</span>
                <TextField label={t('Link')} value={url} fullWidth slotProps={{ htmlInput: { readOnly: true } }} />
                <Button variant="contained" sx={{ alignSelf: 'flex-start' }} onClick={() => void copy(url)}>{t('Copy link')}</Button>
              </Stack>
            </Alert>
          )}
          <Form form={form} label={t('New link')}>
            <FormText name="label" label={t('What is it for?')} hint={t('Only you and the other admins see this, such as “TV in the lobby”.')} required />
            <FormSelect name="days" label={t('Stops working after')} options={DAYS.map((days) => ({ value: String(days), label: tn(days, '{{count}} day', '{{count}} days') }))} />
            <FormPassword name="password" label={t('Password')} hint={t('Leave it empty to open with the link alone.')} autoComplete="new-password" />
            <FormSubmit>{t('Make a link')}</FormSubmit>
          </Form>
          <Stack spacing={1}>
            <Typography variant="h3">{t('Links so far')}</Typography>
            {links.data ? <Links links={links.data.items} onRevoke={(link) => void revoke(link)} /> : links.error ? <Problem error={links.error} retry={links.reload} /> : <Loading />}
          </Stack>
        </Stack>
      </DialogContent>
      <DialogActions><Button color="inherit" onClick={onClose}>{t('Close')}</Button></DialogActions>
    </Dialog>
  );
}

function Links({ links, onRevoke }: Readonly<{ links: BoardLink[]; onRevoke: (link: BoardLink) => void }>) {
  if (links.length === 0) return <Typography variant="body2" color="text.secondary">{t('None yet.')}</Typography>;
  return (
    <Stack component="ul" spacing={2} sx={{ listStyle: 'none', p: 0, m: 0 }}>
      {links.map((link) => {
        const [state, tone] = STATES[link.status];
        const about = [
          link.expiresAt && t('until {{date}}', { date: formatDate(link.expiresAt.slice(0, 10)) }),
          link.lastUsedAt ? tn(link.uses, 'opened once', 'opened {{count}} times, last {{when}}', { when: formatRelative(link.lastUsedAt) }) : t('not opened yet'),
          link.locked && t('with a password'),
          link.createdBy,
        ];
        return (
          <Stack key={link.id} component="li" direction="row" spacing={1} sx={{ alignItems: 'center' }}>
            <Stack sx={{ flexGrow: 1, minWidth: 0, overflowWrap: 'anywhere' }}>
              <Typography variant="body2" sx={{ fontWeight: 600 }}>{link.label}</Typography>
              <Typography variant="caption">{about.filter(Boolean).join(' · ')}</Typography>
            </Stack>
            <StatusChip label={t(state)} tone={tone} />
            {link.status === 'active' && <Button color="error" onClick={() => onRevoke(link)} aria-label={t('Revoke the link “{{label}}”', { label: link.label })}>{t('Revoke')}</Button>}
          </Stack>
        );
      })}
    </Stack>
  );
}
