/** A text as a QR code, drawn in the page. Always black on white: a scanner reads the contrast. */
import Box from '@mui/material/Box';
import { useMemo } from 'react';
import { qrPath } from './qr.ts';

/** Nothing when the text is too long for a code. */
function drawing(text: string): ReturnType<typeof qrPath> | null {
  try {
    return qrPath(text);
  } catch {
    return null;
  }
}

/** `size`: its width in pixels. `label`: what a screen reader says. */
export function QrCode({ text, size = 96, label = `QR code for ${text}` }: Readonly<{ text: string; size?: number; label?: string }>) {
  const code = useMemo(() => drawing(text), [text]);
  if (!code) return null;
  return (
    <Box component="svg" role="img" aria-label={label} viewBox={`0 0 ${code.size} ${code.size}`} shapeRendering="crispEdges" sx={{ display: 'block', flex: 'none', width: size, maxWidth: '100%', height: 'auto', bgcolor: '#fff' }}>
      <path d={code.path} fill="#000" />
    </Box>
  );
}
