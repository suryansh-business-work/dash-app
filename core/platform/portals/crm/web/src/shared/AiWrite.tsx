/** "Write with AI" for one lead: what the message is for, and a draft made from what the CRM knows and was said before. */
import { errorMessage, notifyError, request, usePortal } from '@dashapp/platform-ui';
import AutoAwesomeOutlined from '@mui/icons-material/AutoAwesomeOutlined';
import Button from '@mui/material/Button';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import { useState } from 'react';
import { crmPath } from '../api.ts';

type Props = Readonly<{
  lead: string;
  channel: 'whatsapp' | 'sms' | 'email';
  /** The email of the lead's log that is answered. */
  answers?: string;
  /** Something was said before: a draft needs no words of its own. */
  talking?: boolean;
  disabled?: boolean;
  onText: (text: string) => void;
}>;

export function AiWrite({ lead, channel, answers = '', talking = false, disabled = false, onText }: Props) {
  const { org } = usePortal();
  const [goal, setGoal] = useState('');
  const [busy, setBusy] = useState(false);
  const write = async () => {
    setBusy(true);
    try {
      const made = await request<{ message: string }>(`${crmPath(org.slug)}/leads/${encodeURIComponent(lead)}/draft`, { method: 'POST', body: { channel, goal, answers } });
      onText(made.message);
    } catch (e) {
      notifyError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Stack direction={{ xs: 'column', sm: 'row' }} spacing={1} sx={{ alignItems: { sm: 'center' } }}>
      <TextField size="small" fullWidth label="What should it say?" value={goal} disabled={disabled} onChange={(e) => setGoal(e.target.value)} slotProps={{ htmlInput: { maxLength: 600 } }} />
      <Button startIcon={<AutoAwesomeOutlined />} sx={{ flexShrink: 0 }} disabled={disabled || busy || !(talking || goal.trim())} onClick={() => void write()}>{busy ? 'Writing…' : 'Write with AI'}</Button>
    </Stack>
  );
}
