import { Alert, Card, CardContent, FormControlLabel, Switch, Typography } from '@mui/material';
import { useState } from 'react';
import type { CompanySettings } from '../../../server/platform/companySchemas.ts';
import { api, useApi } from '../../api.ts';

/** Whether companies may sign themselves up. It opens a door for anybody, so it says what that means. */
export function CompanyDoor() {
  const { data, error, setData } = useApi<CompanySettings>('/platform/company-sign-up');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  if (!data) return error ? <Alert severity="error">{error}</Alert> : null;
  const change = async (open: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      setData(await api<CompanySettings>('/platform/company-sign-up', { method: 'PUT', body: { open, version: data.version } }));
    } catch (failed) {
      setProblem(failed instanceof Error ? failed.message.replace(/^open: /, '') : 'Could not save this');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card>
      <CardContent>
        <Typography variant="h6" component="h3">New companies</Typography>
        <Typography variant="body2" color="text.secondary">
          When this is on, anybody can set up an organization of their own with a trial of an offered plan. They prove their email address with a code first.
        </Typography>
        <FormControlLabel sx={{ minHeight: 44, mt: 1 }} control={<Switch checked={data.open} disabled={busy} onChange={(_, open) => void change(open)} />} label="Companies can sign themselves up" />
        {problem && <Alert severity="error" sx={{ mt: 1 }}>{problem}</Alert>}
      </CardContent>
    </Card>
  );
}
