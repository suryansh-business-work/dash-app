/** The account of an employee: what it opens, what HR asked Admin to change, and help to sign in. */
import {
  Card, errorMessage, FormAutocomplete, FormDialog, formatDate, formatDateTime, FormSelect, FormText, KeyValues, notifyError, notifySuccess, StatusChip, useApi, useConfirm, useFormScope, useSchemaForm, rules, y,
  type FormOption,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrApi, hrDelete, hrPost, text, type Rec } from '../api.ts';
import { Loaded } from '../common.tsx';
import { label, picks } from '../labels.ts';
import { ACCOUNT_ROLE, ACTION, canTakeBack, standing, withPortals, type Access } from './access.ts';
import { accountShape } from './schemas.ts';

const ROLES = picks({ member: ACCOUNT_ROLE.member!, admin: ACCOUNT_ROLE.admin! });

/** Role and portals; `usual` are the portals most people of their department have. */
export function AccountFields({ at = '', portals, usual = [] }: Readonly<{ at?: string; portals: FormOption[]; usual?: string[] }>) {
  const { watch, setValue } = useFormScope();
  const chosen = watch(`${at}portals`) as string[];
  const names = portals.filter((p) => usual.includes(p.value)).map((p) => p.label);
  return (
    <>
      <FormSelect name={`${at}role`} label="Role" options={ROLES} hint="An admin manages the organization in every portal they can open." />
      <FormAutocomplete name={`${at}portals`} label="Portals" multiple required options={portals} />
      {usual.some((p) => !chosen.includes(p)) && (
        <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
          <Typography variant="body2" color="text.secondary">Most people of the department also have: {names.join(', ')}</Typography>
          <Button size="small" color="inherit" variant="outlined" onClick={() => setValue(`${at}portals`, [...new Set([...chosen, ...usual])], { shouldValidate: true })}>Add them</Button>
        </Stack>
      )}
    </>
  );
}

export const askSchema = y.object({
  action: y.string().required(),
  role: y.string().when('action', ([action], s) => (withPortals(action) ? accountShape.role : s)),
  portals: y.array().of(y.string().required()).required().when('action', ([action], s) => (withPortals(action) ? s.min(1, 'Choose at least one portal') : s.transform(() => []))),
  note: rules.text(500),
});

type AskProps = Readonly<{ org: string; employee: Rec; access: Access; onClose: () => void; onDone: () => void }>;

function AskDialog({ org, employee, access, onClose, onDone }: AskProps) {
  const { member } = access;
  const outside = access.blocked ? 'restore' : 'invite';
  const offered = picks(ACTION).filter((o) => (member ? !['invite', 'restore'].includes(o.value) : o.value === outside));
  const form = useSchemaForm(askSchema, {
    defaultValues: { action: offered[0]!.value, role: member?.role ?? 'member', portals: member?.portals ?? ['employee'], note: '' },
    onSubmit: async (values) => {
      await hrPost(org, `employees/${encodeURIComponent(employee.id)}/access`, values);
      notifySuccess('Admin was asked.');
      onDone();
    },
  });
  return (
    <FormDialog title={`The account of ${text(employee, 'name')}`} submitLabel="Ask Admin" busyLabel="Asking…" form={form} onClose={onClose} description="Admin sees your request and decides.">
      <FormSelect name="action" label="What Admin should do" options={offered} />
      {withPortals(form.watch('action')) && <AccountFields portals={access.portals} />}
      <FormText name="note" label="Note" multiline minRows={2} />
    </FormDialog>
  );
}

export function AccountPanel({ org, employee, onChanged }: Readonly<{ org: string; employee: Rec; onChanged: () => void }>) {
  const path = `employees/${encodeURIComponent(employee.id)}/access`;
  const state = useApi<Access>(hrApi(org, path));
  const confirm = useConfirm();
  const [asking, setAsking] = useState(false);
  const act = async (action: () => Promise<unknown>, said: string) => {
    try {
      await action();
      notifySuccess(said);
      state.reload();
      onChanged();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  const help = async () => {
    const sure = await confirm({ title: 'Send sign-in help?', message: `${text(employee, 'email')} gets an email with the page where they choose a new password themselves.`, confirmLabel: 'Send' });
    if (sure) await act(() => hrPost(org, `${path}/mail`), 'The email is on its way.');
  };
  return (
    <Loaded state={state}>
      {(access) => {
        const { member, requests } = access;
        const waiting = requests.some((r) => r.status === 'asked');
        const names = (ids: string[]) => ids.map((id) => access.portals.find((p) => p.value === id)?.label ?? id).join(', ');
        return (
          <Stack spacing={1.5}>
            <Card title="Account">
              <Stack spacing={1.5}>
                {member ? <KeyValues items={[['Signs in with', member.email], ['Role', label(ACCOUNT_ROLE, member.role)], ['Portals', names(member.portals) || 'None']]} />
                  : <Alert severity="info">{access.blocked ? 'Their sign-in is blocked. Admin keeps what they could open.' : 'They have no account in this organization, so they cannot sign in.'}</Alert>}
                <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
                  <Button variant="outlined" color="inherit" disabled={waiting || member?.role === 'owner'} onClick={() => setAsking(true)}>{member || access.blocked ? 'Ask for a change' : 'Ask for an account'}</Button>
                  {member && <Button variant="outlined" color="inherit" onClick={() => void help()}>Send sign-in help</Button>}
                  <Link href={access.admin} variant="body2">Open Admin</Link>
                </Stack>
              </Stack>
            </Card>
            <Card title="Asked for">
              {requests.length === 0 ? <Typography variant="body2" color="text.secondary">Nothing was asked yet.</Typography> : (
                <Stack spacing={1.5}>
                  {requests.map((r) => {
                    const [state, tone] = standing(r);
                    return (
                    <Box key={r.id}>
                      <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                        <Typography variant="body2" sx={{ fontWeight: 600, flexGrow: 1 }}>{label(ACTION, r.action)}{r.portals.length > 0 && `: ${names(r.portals)}`}</Typography>
                        <StatusChip label={state} tone={tone} />
                        {canTakeBack(r) && <Button size="small" color="error" onClick={() => void act(() => hrDelete(org, `${path}?request=${encodeURIComponent(r.id)}`), 'The request is taken back.')}>Take back</Button>}
                      </Stack>
                      <Typography variant="caption" color="text.secondary" component="p">{`${r.by}, ${formatDateTime(r.at)}`}{r.due && ` · for ${formatDate(r.due)}`}{r.note && ` · ${r.note}`}</Typography>
                      {r.answeredBy && <Typography variant="caption" color="text.secondary" component="p">{`Answered by ${r.answeredBy}, ${formatDateTime(r.answeredAt)}`}{r.answer && ` · ${r.answer}`}</Typography>}
                      {r.accessAnswer && <Typography variant="caption" color="text.secondary" component="p">{r.accessAnswer}</Typography>}
                    </Box>
                    );
                  })}
                </Stack>
              )}
            </Card>
            {asking && <AskDialog org={org} employee={employee} access={access} onClose={() => setAsking(false)} onDone={() => { setAsking(false); state.reload(); onChanged(); }} />}
          </Stack>
        );
      }}
    </Loaded>
  );
}
