/** One SMS to a lead or a contact, from their page. It goes out like every message and is kept in their history. */
import { ActionButton, FormDialog, FormSelect, FormText, notifySuccess, request, usePortal, useSchemaForm } from '@dashapp/platform-ui';
import SmsOutlined from '@mui/icons-material/SmsOutlined';
import { useState } from 'react';
import { crmPath } from '../api.ts';
import { smsSchema } from '../schemas.ts';
import { AiWrite } from './AiWrite.tsx';

type To = Readonly<{ module: 'leads' | 'contacts'; id: string; name: string; numbers: string[] }>;

function SmsDialog({ module, id, name, numbers, onClose, onSent }: To & Readonly<{ onClose: () => void; onSent: () => void }>) {
  const { org } = usePortal();
  const form = useSchemaForm(smsSchema, {
    defaultValues: { to: numbers[0]!, text: '' },
    onSubmit: async (body) => {
      await request(`${crmPath(org.slug)}/${module}/${encodeURIComponent(id)}/sms`, { method: 'POST', body });
      notifySuccess('The SMS is on its way.');
      onSent();
      onClose();
    },
  });
  return (
    <FormDialog title={`SMS to ${name}`} submitLabel="Send SMS" form={form} onClose={onClose}>
      <FormSelect name="to" label="To" options={numbers.map((n) => ({ value: n, label: n }))} />
      {module === 'leads' && <AiWrite lead={id} channel="sms" onText={(text) => form.setValue('text', text, { shouldValidate: true })} />}
      <FormText name="text" label="Message" multiline minRows={3} hint={`${form.watch('text').length} of 480 characters. A phone company counts 160 as one SMS.`} />
    </FormDialog>
  );
}

export function SmsButton({ reason, onSent, ...to }: To & Readonly<{ reason?: string | null; onSent: () => void }>) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ActionButton label="SMS" icon={<SmsOutlined />} onClick={() => setOpen(true)} disabledReason={reason ?? (to.numbers.length ? null : 'No phone number on file')} />
      {open && <SmsDialog {...to} onClose={() => setOpen(false)} onSent={onSent} />}
    </>
  );
}
