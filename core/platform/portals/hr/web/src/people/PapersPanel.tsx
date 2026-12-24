/** Contracts, policies and documents of Legal that an employee is asked to sign, and where each one stands. */
import {
  Card, errorMessage, FormAutocomplete, FormCheckbox, FormDialog, formatDateTime, FormText, notifyError, notifySuccess, rules, StatusChip, useApi, useConfirm, useSchemaForm, y, type Tone,
} from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrApi, hrPost, text, type Rec } from '../api.ts';
import { Loaded } from '../common.tsx';
import { label } from '../labels.ts';

type Paper = { id: string; kind: string; title: string };
type Asked = { id: string; paper: string; kind: string; title: string; status: string; /** HR asked, not Legal itself. */ ours: boolean; by: string; at: string; closedAt: string | null; reason: string | null };
/** Papers that Legal keeps together, such as the joining papers. */
type Group = { id: string; name: string; papers: string[] };
export type Papers = { papers: Paper[]; groups: Group[]; asked: Asked[] };

const KIND: Record<string, string> = { document: 'Document', contract: 'Contract', policy: 'Policy' };
const STATUS: Record<string, string> = {
  asked: 'Waiting for Legal', sent: 'Sent', opened: 'Opened', signed: 'Signed', declined: 'Declined', cancelled: 'Cancelled', expired: 'Expired', 'to-read': 'To read',
};
const WAITING = ['asked', 'sent', 'opened', 'to-read'];
const TONE: Record<string, Tone> = { asked: 'warn', sent: 'info', opened: 'info', signed: 'good', declined: 'bad' };

export const papersSchema = y.object({ papers: y.array().of(y.string().required()).required().min(1, 'Choose at least one paper'), message: rules.text(1000), readOnly: y.boolean().required() });

function AskToSign({ org, employee, papers, groups, onClose, onDone }: Readonly<{ org: string; employee: Rec; papers: Paper[]; groups: Group[]; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(papersSchema, {
    defaultValues: { papers: [] as string[], message: '', readOnly: false },
    onSubmit: async (values) => {
      const { asked, waiting } = await hrPost<{ asked: number; waiting: number }>(org, 'legal', { employees: [employee.id], ...values });
      if (values.readOnly) notifySuccess(asked ? `Given to read: ${asked}.` : 'They have it to read already.');
      else notifySuccess(asked ? `Asked for: ${asked}.` : `They were asked before and have not answered: ${waiting}.`);
      onDone();
    },
  });
  return (
    <FormDialog title={`Papers for ${text(employee, 'name')}`} submitLabel="Ask" busyLabel="Asking…" form={form} onClose={onClose} description="Legal sends each paper to their work email with a private link. They read and sign it there, or in the Employee portal.">
      {groups.length > 0 && (
        <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap', alignItems: 'center' }}>
          <Typography variant="body2" color="text.secondary">Add a group:</Typography>
          {groups.map((g) => (
            <Button key={g.id} size="small" variant="outlined" color="inherit" onClick={() => form.setValue('papers', [...new Set([...form.getValues('papers'), ...g.papers])], { shouldDirty: true, shouldValidate: true })}>{g.name}</Button>
          ))}
        </Stack>
      )}
      <FormAutocomplete name="papers" label="Papers" multiple required options={papers.map((p) => ({ value: p.id, label: `${p.title} (${label(KIND, p.kind)})` }))} />
      <FormCheckbox name="readOnly" label="Only to read: nothing to sign" />
      <FormText name="message" label="Message" hint="It stands in the email." multiline minRows={2} />
    </FormDialog>
  );
}

export function PapersPanel({ org, employee }: Readonly<{ org: string; employee: Rec }>) {
  const state = useApi<Papers>(hrApi(org, `employees/${encodeURIComponent(employee.id)}/legal`));
  const [asking, setAsking] = useState(false);
  const confirm = useConfirm();
  const takeBack = async (a: Asked) => {
    const sure = await confirm({ title: `Take “${a.title}” back?`, message: 'They can no longer sign it with the link they got. You can ask again later.', confirmLabel: 'Take back', destructive: true });
    if (!sure) return;
    try {
      await hrPost(org, `legal/${encodeURIComponent(a.id)}/withdraw`);
      notifySuccess('The request is taken back.');
    } catch (error) {
      notifyError(errorMessage(error));
    }
    state.reload();
  };
  return (
    <Loaded state={state}>
      {({ papers, groups, asked }) => (
        <Card title="Papers to sign">
          <Stack spacing={1.5}>
            {papers.length === 0 ? <Typography variant="body2" color="text.secondary">Legal has no contract, policy or document in use. Add one there first.</Typography>
              : <Box><Button variant="outlined" color="inherit" onClick={() => setAsking(true)}>Ask them to sign</Button></Box>}
            {asked.length === 0 ? <Typography variant="body2" color="text.secondary">They were not asked to sign anything yet.</Typography> : asked.map((a) => (
              <Box key={a.id}>
                <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                  <Typography variant="body2" sx={{ fontWeight: 600, flexGrow: 1 }}>{a.title}</Typography>
                  <StatusChip label={label(STATUS, a.status)} tone={TONE[a.status] ?? 'neutral'} />
                  {a.ours && WAITING.includes(a.status) && <Button size="small" color="error" onClick={() => void takeBack(a)}>Take back</Button>}
                </Stack>
                <Typography variant="caption" color="text.secondary" component="p">
                  {`${label(KIND, a.kind)} · ${a.by}, ${formatDateTime(a.at)}`}{a.closedAt && ` · closed ${formatDateTime(a.closedAt)}`}{a.reason && ` · ${a.reason}`}
                </Typography>
              </Box>
            ))}
          </Stack>
          {asking && <AskToSign org={org} employee={employee} papers={papers} groups={groups} onClose={() => setAsking(false)} onDone={() => { setAsking(false); state.reload(); }} />}
        </Card>
      )}
    </Loaded>
  );
}
