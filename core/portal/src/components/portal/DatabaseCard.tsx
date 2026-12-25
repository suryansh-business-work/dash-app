import Storage from '@mui/icons-material/StorageOutlined';
import { Alert, Box, Button, Card, CardContent, Chip, FormControlLabel, Radio, RadioGroup, Stack, TextField, Typography } from '@mui/material';
import { useState } from 'react';
import { api, ApiError } from '../../api.ts';
import { monoFont } from '../../theme.ts';
import type { DatabaseInfo, PortalState } from './api.ts';
import { FormDrawer } from '../FormDrawer.tsx';

const size = (bytes: number | null) => (bytes === null ? '—' : new Intl.NumberFormat(undefined, { style: 'unit', unit: bytes > 1_048_576 ? 'megabyte' : 'kilobyte', maximumFractionDigits: 1 }).format(bytes / (bytes > 1_048_576 ? 1_048_576 : 1024)));

/** One portal database: where it lives, its collections and record counts. With `editPath`, it can move to another server. */
export function DatabaseCard({ info, title, editPath, onSaved }: Readonly<{ info: DatabaseInfo; title: string; editPath?: string; onSaved?: (state: PortalState) => void }>) {
  const [open, setOpen] = useState(false);
  const [server, setServer] = useState<'portal' | 'custom'>(info.server);
  const [uri, setUri] = useState('');
  const [dbName, setDbName] = useState(info.customName ? info.name : '');
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);

  const save = async () => {
    if (!editPath) return;
    setBusy(true);
    setErrors({});
    try {
      onSaved?.(await api<PortalState>(editPath, { method: 'PUT', body: { server, uri, dbName } }));
      setOpen(false);
      setUri('');
    } catch (error) {
      if (error instanceof ApiError && Object.keys(error.fields).length) setErrors(error.fields);
      else setErrors({ form: error instanceof Error ? error.message : 'Save failed' });
    } finally {
      setBusy(false);
    }
  };

  const close = () => {
    setOpen(false);
    setServer(info.server);
    setUri('');
    setDbName(info.customName ? info.name : '');
    setErrors({});
  };

  return (
    <Card>
      <CardContent>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mb: 1 }}>
          <Storage fontSize="small" color="action" />
          <Typography variant="h6" component="h3" sx={{ flexGrow: 1 }}>{title}</Typography>
          <Chip size="small" variant="outlined" label={info.server === 'portal' ? 'Portal MongoDB' : 'Custom server'} />
          {editPath && <Button variant="outlined" onClick={() => setOpen(true)}>Change</Button>}
        </Stack>
        <Typography sx={{ fontFamily: monoFont, fontSize: 13, wordBreak: 'break-all' }}>{info.name}</Typography>
        {info.hint && <Typography variant="caption" color="text.secondary" sx={{ fontFamily: monoFont }}>{info.hint}</Typography>}
        {info.error && <Alert severity="error" sx={{ mt: 1 }}>{info.error}</Alert>}
        <Box sx={{ display: 'flex', flexWrap: 'wrap', gap: 0.75, mt: 1.5 }}>
          {info.collections.map((collection) => <Chip key={collection.id} size="small" label={`${collection.name}: ${collection.count}`} />)}
          <Chip size="small" variant="outlined" label={`Data ${size(info.sizeBytes)}`} />
        </Box>
      </CardContent>
      <FormDrawer
        title={`${title} database`} open={open} onClose={close} onSubmit={(event) => { event.preventDefault(); void save(); }} busy={busy}
        actions={<Button type="submit" variant="contained" disabled={busy}>{busy ? 'Testing…' : 'Test and save'}</Button>}
      >
        <RadioGroup value={server} onChange={(event) => setServer(event.target.value as 'portal' | 'custom')}>
          <FormControlLabel value="portal" control={<Radio size="small" />} label={`Portal MongoDB (database ${info.defaultName})`} />
          <FormControlLabel value="custom" control={<Radio size="small" />} label="Custom MongoDB server" />
        </RadioGroup>
        {server === 'custom' && (
          <Stack spacing={1.5} sx={{ mt: 1 }}>
            <TextField label="Connection string" type="password" value={uri} onChange={(event) => setUri(event.target.value)} autoComplete="off"
              error={!!errors.uri} helperText={errors.uri ?? (info.server === 'custom' ? `Saved (${info.hint}). Leave blank to keep it.` : 'mongodb+srv://user:password@cluster/… — stored encrypted and tested before saving.')} />
            <TextField label="Database name (optional)" value={dbName} onChange={(event) => setDbName(event.target.value)} placeholder={info.defaultName} error={!!errors.dbName} helperText={errors.dbName ?? 'Blank uses the per-app name.'} />
          </Stack>
        )}
        <Alert severity="info" sx={{ mt: 2 }}>Records are not copied between servers. Move or export them first if you need them.</Alert>
        {errors.form && <Alert severity="error" sx={{ mt: 1 }}>{errors.form}</Alert>}
      </FormDrawer>
    </Card>
  );
}
