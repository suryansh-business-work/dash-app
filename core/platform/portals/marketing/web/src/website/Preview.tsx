/** How one version of a campaign looks on the website, near enough to judge it. */
import Box from '@mui/material/Box';
import Typography from '@mui/material/Typography';
import { isBar, type CampaignInput, type Variant } from './api.ts';

/** Black or white, whichever is read more easily on a colour. The website's script decides the same way. */
export function ink(colour: string): string {
  const n = Number.parseInt(colour.slice(1), 16);
  const light = 0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255);
  return light > 140 ? '#111111' : '#ffffff';
}

const field = { border: '1px solid #767676', borderRadius: 1, px: 1, py: 0.75, mt: 1, bgcolor: '#ffffff', color: '#595959', fontSize: 13 };

export function Preview({ campaign: c, variant: v }: Readonly<{ campaign: CampaignInput; variant: Variant }>) {
  const bar = isBar(c.kind);
  const plain = c.kind === 'bar' || c.kind === 'bottom' ? '#111111' : '#ffffff';
  const back = v.background || (c.kind === 'look' ? c.accent : plain);
  const front = v.color || ink(back);
  const label = v.buttonLabel || (c.form.on ? 'Send' : '');
  return (
    <Box
      role="img"
      aria-label={`Preview: ${v.title || v.text || 'empty'}`}
      sx={{
        bgcolor: back, color: front, p: bar ? 1.5 : 2.5, borderRadius: bar ? 0 : 2, boxShadow: bar ? 0 : 4, maxWidth: bar ? 'none' : 360,
        display: bar ? 'flex' : 'block', gap: 2, alignItems: 'center', justifyContent: 'center', flexWrap: 'wrap',
      }}
    >
      {v.image && <Box component="img" src={v.image} alt="" sx={{ width: bar ? 'auto' : '100%', height: bar ? 32 : 'auto', borderRadius: 1, mb: bar ? 0 : 1.5 }} />}
      {v.video && <Typography component="p" sx={{ fontSize: 13 }}>▶ Video</Typography>}
      <Typography component="p" sx={{ fontWeight: 600, fontSize: bar ? 16 : 20 }}>{v.title}</Typography>
      <Typography component="p">{v.text}</Typography>
      {c.countdown && <Typography component="p" sx={{ fontWeight: 700, fontSize: bar ? 16 : 22 }}>2 days 03:04:05</Typography>}
      {c.form.on && (
        <>
          {c.form.askName && <Box sx={field}>Your name</Box>}
          <Box sx={field}>Your email</Box>
          {c.form.askPhone && <Box sx={field}>Your phone</Box>}
          {c.form.askMessage && <Box sx={field}>Your message</Box>}
          <Typography component="p" sx={{ fontSize: 13, mt: 1 }}>☐ {c.form.consent}</Typography>
        </>
      )}
      {label && <Box component="span" sx={{ display: 'inline-block', mt: bar ? 0 : 1.5, px: 2, py: 1, borderRadius: 1, bgcolor: front, color: back, fontWeight: 600 }}>{label}</Box>}
    </Box>
  );
}
