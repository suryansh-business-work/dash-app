/** Fields the arranging of shop pages needs: a link into the shop, and a picture that uploads as soon as it is chosen. */
import { errorMessage, FormAutocomplete, uploadFile, useApi, useFormField } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import FormHelperText from '@mui/material/FormHelperText';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';
import { createContext, useContext, useState, type ReactNode } from 'react';
import { useShop } from '../common.tsx';

type Place = { link: string; label: string };
const Places = createContext<readonly Place[]>([]);
/** Reads the places of the shop once for all the links inside. */
export function WithPlaces({ children }: Readonly<{ children: ReactNode }>) {
  const { api } = useShop();
  return <Places.Provider value={useApi<Place[]>(`${api}/places`).data ?? []}>{children}</Places.Provider>;
}

/** Where something leads: a page of the shop, or an address one types. */
export function FormLink({ name, label, hint = 'Choose a page of the shop, or type an address with https://.' }: Readonly<{ name: string; label: string; hint?: string }>) {
  return <FormAutocomplete freeSolo name={name} label={label} hint={hint} options={useContext(Places).map((p) => ({ value: p.link, label: p.label }))} />;
}

const MOST = 5 * 1024 * 1024;

export function FormPicture({ name, label, hint }: Readonly<{ name: string; label: string; hint?: string }>) {
  const { api, org } = useShop();
  const { value, onChange, error, inputRef } = useFormField<string | null>(name);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const choose = async (file: File | undefined) => {
    if (!file) return;
    if (!file.type.startsWith('image/')) return setProblem('Choose a picture.');
    if (file.size > MOST) return setProblem('Choose a picture of at most 5 MB.');
    setProblem(null);
    setBusy(true);
    try {
      onChange((await uploadFile(org, file, null)).id);
    } catch (failed) {
      setProblem(errorMessage(failed));
    } finally {
      setBusy(false);
    }
  };
  const wrong = problem ?? error;
  return (
    <Stack spacing={0.5} role="group" aria-label={label}>
      <Typography variant="body2">{label}</Typography>
      {value && <Box component="img" src={`${api}/pictures/${encodeURIComponent(value)}`} alt="" sx={{ maxWidth: 240, width: '100%', maxHeight: 120, objectFit: 'cover', borderRadius: 1 }} />}
      <Stack direction="row" sx={{ gap: 1, flexWrap: 'wrap' }}>
        <Button component="label" variant="outlined" color="inherit" disabled={busy} sx={{ minHeight: 44, '&:focus-within': { outline: 2, outlineColor: 'primary.main' } }}>
          {busy ? 'Uploading...' : value ? 'Choose another' : 'Choose a picture'}
          <Box component="input" type="file" accept="image/*" ref={inputRef} aria-label={label} onChange={(e: React.ChangeEvent<HTMLInputElement>) => { void choose(e.target.files?.[0]); e.target.value = ''; }}
            sx={{ position: 'absolute', width: 1, height: 1, opacity: 0, overflow: 'hidden' }} />
        </Button>
        {value && <Button color="inherit" onClick={() => onChange(null)} aria-label={`Remove: ${label}`}>Remove</Button>}
      </Stack>
      {(wrong || hint) && <FormHelperText error={!!wrong} role={wrong ? 'alert' : undefined}>{wrong ?? hint}</FormHelperText>}
    </Stack>
  );
}
