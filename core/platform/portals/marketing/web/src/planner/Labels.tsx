/** Labels of posts with the colour the organization gave them. */
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Chip from '@mui/material/Chip';
import Stack from '@mui/material/Stack';
import Typography from '@mui/material/Typography';

type Colors = Record<string, string>;
const Dot = ({ color }: Readonly<{ color: string }>) => <Box component="span" data-color={color} sx={{ width: 12, height: 12, borderRadius: '50%', bgcolor: color, border: 1, borderColor: 'divider', flexShrink: 0 }} />;

/** The colour is a dot beside the words, so they stay readable whatever it is. */
export const Label = ({ name, colors }: Readonly<{ name: string; colors: Colors }>) =>
  <Chip size="small" label={<Box component="span" sx={{ display: 'flex', gap: 0.75, alignItems: 'center' }}>{colors[name] && <Dot color={colors[name]} />}{name}</Box>} />;

export const Labels = ({ names, colors }: Readonly<{ names: string[]; colors: Colors }>) =>
  <Stack direction="row" sx={{ gap: 0.5, flexWrap: 'wrap' }}>{names.map((n) => <Label key={n} name={n} colors={colors} />)}</Stack>;

/** A colour for each label of the list; none is fine. */
export function LabelColors({ names, colors, onChange, error }: Readonly<{ names: string[]; colors: Colors; onChange: (next: Colors) => void; error?: string }>) {
  const without = (name: string) => Object.fromEntries(Object.entries(colors).filter(([n]) => n !== name));
  if (names.length === 0) return null;
  return (
    <Box role="group" aria-label="Colours of labels" sx={{ display: 'grid', gap: 1, gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))' }}>
      {names.map((name) => (
        <Stack key={name} direction="row" sx={{ gap: 1, alignItems: 'center' }}>
          <Box component="input" type="color" aria-label={`Colour of ${name}`} value={colors[name] ?? '#9e9e9e'} onChange={(e) => onChange({ ...colors, [name]: (e.target as HTMLInputElement).value })} sx={{ width: 44, height: 44, p: 0.25, flexShrink: 0 }} />
          <Typography variant="body2" sx={{ overflowWrap: 'anywhere', flexGrow: 1 }}>{name}</Typography>
          {colors[name] && <Button aria-label={`No colour for ${name}`} onClick={() => onChange(without(name))}>No colour</Button>}
        </Stack>
      ))}
      {error && <Typography variant="body2" color="error" role="alert">{error}</Typography>}
    </Box>
  );
}
