/** The parts of the banner editor that go beyond one fixed layout: AI's first draft, and placing each part by hand. */
import { errorMessage, orgApi, request, usePortal } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Button from '@mui/material/Button';
import Slider from '@mui/material/Slider';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useState } from 'react';

/** What can be placed on a banner. */
export type Part = 'headline' | 'button' | 'logo' | 'logo2' | 'logo3' | 'sticker';
/** Where each part starts, in percent of the banner's width and height. */
export type Free = Partial<Record<Part, { x: number; y: number }>>;
export const PART_NAMES: Record<Part, string> = { headline: 'Headline', button: 'Button', logo: 'Logo', logo2: 'Second logo', logo3: 'Third logo', sticker: 'Sticker' };

/** AI's draft of a banner's words and look. */
export type Suggested = { size: string; headline: string; ctaText: string; style: string; textAt: string };

export function AiBanner({ size, onSuggest }: Readonly<{ size: string; onSuggest: (s: Suggested) => void }>) {
  const { org } = usePortal();
  const [open, setOpen] = useState(false);
  const [brief, setBrief] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState('');
  const suggest = async () => {
    setBusy(true);
    setProblem('');
    try {
      onSuggest(await request<Suggested>(`${orgApi(org.slug)}/banners/design`, { method: 'POST', body: { brief, size } }));
      setOpen(false);
    } catch (e) {
      setProblem(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  if (!open) return <div><Button size="small" onClick={() => setOpen(true)}>Draft with AI</Button></div>;
  return (
    <Stack spacing={1}>
      <TextField label="What is the banner for?" value={brief} onChange={(e) => setBrief(e.target.value)} helperText="It replaces the headline, button text, look and text position. Read them before you save." size="small" fullWidth multiline />
      {problem && <Alert severity="error">{problem}</Alert>}
      <Stack direction="row" spacing={1}>
        <Button size="small" variant="contained" disabled={busy || !brief.trim()} onClick={() => void suggest()}>{busy ? 'Drafting…' : 'Suggest words and look'}</Button>
        <Button size="small" onClick={() => setOpen(false)}>Close</Button>
      </Stack>
    </Stack>
  );
}

/** One pair of sliders for each part that is on the banner. */
export function PlaceParts({ parts, free, onMove }: Readonly<{ parts: Part[]; free: Free; onMove: (part: Part, axis: 'x' | 'y', value: number) => void }>) {
  return (
    <Stack spacing={1.5}>
      <Typography variant="body2" color="text.secondary">Move each part: across is from the left edge, down is from the top edge.</Typography>
      {parts.map((part) => (
        <Stack key={part} direction="row" spacing={2} sx={{ alignItems: 'center' }}>
          <Typography variant="body2" sx={{ width: 110, flexShrink: 0 }}>{PART_NAMES[part]}</Typography>
          {(['x', 'y'] as const).map((axis) => (
            <Slider key={axis} size="small" min={0} max={95} value={free[part]![axis]} onChange={(_, v) => onMove(part, axis, v as number)} aria-label={`${PART_NAMES[part]} ${axis === 'x' ? 'across' : 'down'}`} valueLabelDisplay="auto" sx={{ flex: 1, minWidth: 80, py: '20px' }} />
          ))}
        </Stack>
      ))}
    </Stack>
  );
}
