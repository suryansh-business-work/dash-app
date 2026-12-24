import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { orgApi, request, useApi, withQuery } from '../api.ts';
import { usePortal } from '../context.ts';
import { notifySuccess } from '../feedback/notify.tsx';
import { FormCheckboxes, FormRadio, FormSwitch } from '../forms/FormFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { useDebounced } from '../hooks.ts';
import { msg, t, tn } from '../i18n/texts.ts';
import { Loading, Problem } from '../kit/display.tsx';
import { FormDialog } from '../kit/FormDialog.tsx';
import { DetailDrawer } from '../layout/SideDrawer.tsx';
import type { MemberLimits, OrgRole } from '../types.ts';
import { y } from '../yup.ts';

type Colleague = { email: string; name: string; role: OrgRole; limits: MemberLimits | null; byRole?: boolean };
type Page = { id: string; label: string; group: string | null };
type Access = { people: Colleague[]; pages: Page[] };

const LIMITS = y.object({
  readOnly: y.boolean().required(),
  which: y.string().oneOf(['all', 'some']).required(),
  pages: y.array().of(y.string().required()).required().when('which', ([which], pages) => (which === 'some' ? pages.min(1, msg('Choose one or more pages.')) : pages)),
});

function what({ role, limits, byRole }: Colleague): string {
  if (role !== 'member') return role === 'owner' ? t('Owner: everything') : t('Admin: everything');
  if (!limits && !byRole) return t('Every page, and may change what members may change');
  const pages = limits?.pages ? tn(limits.pages.length, 'Only {{count}} page', 'Only {{count}} pages') : t('Every page');
  if (byRole) return t('{{pages}}, only to read because of a role from Admin', { pages });
  return limits!.readOnly ? t('{{pages}}, only to read', { pages }) : pages;
}

function LimitsDialog({ person, pages, onClose, onSaved }: Readonly<{ person: Colleague; pages: Page[]; onClose: () => void; onSaved: () => void }>) {
  const { org } = usePortal();
  const hint = person.byRole ? t('A role from Admin lets them only read, whatever is chosen here.') : t('They see the pages, and change nothing.');
  const form = useSchemaForm(LIMITS, {
    defaultValues: { readOnly: person.limits?.readOnly ?? false, which: person.limits?.pages ? 'some' : 'all', pages: person.limits?.pages ?? [] },
    onSubmit: async ({ readOnly, which, pages: chosen }) => {
      const body: MemberLimits = { readOnly, pages: which === 'some' ? chosen : null };
      await request(`${orgApi(org.slug)}/access/${encodeURIComponent(person.email)}`, { method: 'PUT', body });
      notifySuccess(t('Saved what {{person}} may do.', { person: person.name }));
      onSaved();
    },
  });
  return (
    <FormDialog title={t('What {{person}} may do', { person: person.name })} form={form} onClose={onClose}>
      <FormSwitch name="readOnly" label={t('Only read')} hint={hint} />
      <FormRadio name="which" label={t('Pages')} options={[{ value: 'all', label: t('Every page') }, { value: 'some', label: t('Only these') }]} />
      {form.watch('which') === 'some' && <FormCheckboxes name="pages" label={t('Pages they may open')} options={pages.map((page) => ({ value: page.id, label: page.group ? `${page.group}: ${page.label}` : page.label }))} />}
    </FormDialog>
  );
}

/** Who may open this portal, and how far each member may go: for owners and admins (`GET /api/o/:org/access`). */
export function AccessDrawer({ onClose }: Readonly<{ onClose: () => void }>) {
  const { org, definition } = usePortal();
  const [search, setSearch] = useState('');
  const [editing, setEditing] = useState<Colleague | null>(null);
  const q = useDebounced(search, 300);
  const { data, error, reload } = useApi<Access>(withQuery(`${orgApi(org.slug)}/access`, q ? `q=${encodeURIComponent(q)}` : ''));
  return (
    <DetailDrawer open onClose={onClose} title={t('Who may do what')} subtitle={definition.name}>
      <Stack spacing={2}>
        <TextField label={t('Search people')} value={search} onChange={(event) => setSearch(event.target.value)} fullWidth />
        {error && <Problem error={error} retry={reload} />}
        {!data && !error && <Loading />}
        {data && (
          <Box component="ul" aria-label={t('People')} sx={{ listStyle: 'none', m: 0, p: 0 }}>
            {data.people.map((person) => (
              <Box component="li" key={person.email} sx={{ display: 'flex', gap: 1, alignItems: 'center', py: 1.25, borderBottom: 1, borderColor: 'divider' }}>
                <Box sx={{ flexGrow: 1, minWidth: 0 }}>
                  <Typography variant="body2" sx={{ fontWeight: 600, overflowWrap: 'anywhere' }}>{person.name}</Typography>
                  <Typography variant="caption" component="p" color="text.secondary">{what(person)}</Typography>
                </Box>
                {person.role === 'member' && <Button color="inherit" variant="outlined" aria-label={t('Change what {{person}} may do', { person: person.name })} onClick={() => setEditing(person)}>{t('Change')}</Button>}
              </Box>
            ))}
          </Box>
        )}
        {data?.people.length === 0 && <Typography variant="body2" color="text.secondary">{t('Nobody found.')}</Typography>}
      </Stack>
      {editing && <LimitsDialog person={editing} pages={data!.pages} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); reload(); }} />}
    </DetailDrawer>
  );
}
