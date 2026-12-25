/** A small board of emoji to put into a message. */
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import IconButton from '@mui/material/IconButton';
import Popover from '@mui/material/Popover';
import { useState } from 'react';

const EMOJIS = [
  ['😀', 'Happy face'], ['😂', 'Tears of joy'], ['😊', 'Smile'], ['😍', 'Heart eyes'], ['😉', 'Wink'], ['😎', 'Sunglasses'], ['🤔', 'Thinking'], ['😅', 'Relieved laugh'],
  ['😢', 'Sad'], ['😮', 'Surprised'], ['🙏', 'Thank you'], ['👍', 'Thumbs up'], ['👎', 'Thumbs down'], ['👏', 'Clapping'], ['👋', 'Wave'], ['🙌', 'Hands up'],
  ['💪', 'Strong'], ['🤝', 'Handshake'], ['❤️', 'Heart'], ['🔥', 'Fire'], ['✨', 'Sparkles'], ['🎉', 'Party'], ['🎁', 'Gift'], ['⭐', 'Star'],
  ['✅', 'Done'], ['❌', 'No'], ['⏰', 'Clock'], ['📅', 'Calendar'], ['📍', 'Place'], ['📞', 'Phone'], ['🛒', 'Cart'], ['🚚', 'Delivery'],
] as const;

export function Emojis({ onPick }: Readonly<{ onPick: (emoji: string) => void }>) {
  const [at, setAt] = useState<HTMLElement | null>(null);
  return (
    <>
      <Button onClick={(e) => setAt(e.currentTarget)} aria-haspopup="dialog">Add an emoji</Button>
      <Popover open={Boolean(at)} anchorEl={at} onClose={() => setAt(null)} anchorOrigin={{ vertical: 'bottom', horizontal: 'left' }} slotProps={{ paper: { role: 'dialog', 'aria-label': 'Emoji' } }}>
        <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(8, 1fr)', p: 1 }}>
          {EMOJIS.map(([emoji, name]) => <IconButton key={name} aria-label={name} title={name} onClick={() => { onPick(emoji); setAt(null); }} sx={{ color: 'text.primary' }}>{emoji}</IconButton>)}
        </Box>
      </Popover>
    </>
  );
}
