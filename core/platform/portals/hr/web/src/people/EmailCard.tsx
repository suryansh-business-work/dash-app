/** Proves that an address is theirs: a code goes out, the employee reads it to HR, HR types it in. */
import { Card, errorMessage, formatDate, FormDialog, FormText, notifyError, notifySuccess, StatusChip, useSchemaForm, y } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { useState } from 'react';
import { hrPost, type Emails } from '../api.ts';

type Which = keyof Emails;
const NAME: Record<Which, string> = { work: 'Work email', personal: 'Personal email' };

export const codeSchema = y.object({ code: y.string().trim().matches(/^\d{6}$/, 'Enter the 6 digits of the code').required('Enter the 6 digits of the code') });

function CodeDialog({ org, id, which, address, onClose, onDone }: Readonly<{ org: string; id: string; which: Which; address: string; onClose: () => void; onDone: () => void }>) {
  const form = useSchemaForm(codeSchema, {
    defaultValues: { code: '' },
    onSubmit: async (values) => {
      await hrPost(org, `employees/${encodeURIComponent(id)}/emails/${which}/verify`, values);
      notifySuccess(`${address} is confirmed.`);
      onDone();
    },
  });
  return (
    <FormDialog title={`Confirm ${address}`} submitLabel="Confirm" form={form} onClose={onClose} description="Ask them for the code they got by email.">
      <FormText name="code" label="Code" required slotProps={{ htmlInput: { inputMode: 'numeric', autoComplete: 'one-time-code', maxLength: 6 } }} />
    </FormDialog>
  );
}

export function EmailCard({ org, id, emails, onChanged }: Readonly<{ org: string; id: string; emails: Emails; onChanged: () => void }>) {
  const [typing, setTyping] = useState<Which | null>(null);
  const send = async (which: Which) => {
    try {
      await hrPost(org, `employees/${encodeURIComponent(id)}/emails/${which}/code`);
      notifySuccess(`A code is on its way to ${emails[which].address}.`);
      onChanged();
    } catch (error) {
      notifyError(errorMessage(error));
    }
  };
  return (
    <Card title="Confirmed addresses">
      <Stack spacing={1.5}>
        {(['work', 'personal'] as const).filter((which) => emails[which].address).map((which) => {
          const e = emails[which];
          return (
            <Stack key={which} spacing={0.5} role="group" aria-label={NAME[which]}>
              <Stack direction="row" sx={{ gap: 1, alignItems: 'center', flexWrap: 'wrap' }}>
                <Typography variant="body2" sx={{ flexGrow: 1, overflowWrap: 'anywhere' }}>{e.address}</Typography>
                <StatusChip label={e.verified ? 'Confirmed' : 'Not confirmed'} tone={e.verified ? 'good' : 'neutral'} />
              </Stack>
              {e.verifiedAt ? <Typography variant="caption" color="text.secondary">Since {formatDate(e.verifiedAt.slice(0, 10))}</Typography> : (
                <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
                  {e.waiting && <Button size="small" variant="contained" color="inherit" onClick={() => setTyping(which)}>Enter the code</Button>}
                  <Button size="small" variant="outlined" color="inherit" onClick={() => void send(which)}>{e.waiting ? 'Send a new code' : 'Send a code'}</Button>
                </Stack>
              )}
            </Stack>
          );
        })}
      </Stack>
      {typing && <CodeDialog org={org} id={id} which={typing} address={emails[typing].address} onClose={() => setTyping(null)} onDone={() => { setTyping(null); onChanged(); }} />}
    </Card>
  );
}
