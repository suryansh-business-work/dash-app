/** Every emoji, by group or found by its name; the ones used last come first. The list is loaded when it is first opened. */
import { errorMessage, notifyError, t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Button from '@mui/material/Button';
import Popover from '@mui/material/Popover';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useState } from 'react';

type Emoji = { emoji: string; name: string };
type Group = { group: string; items: Emoji[] };

const KEY = 'dashapp.chat-emoji';
const MOST_RECENT = 16;
/** Found names shown at once. */
const MOST_FOUND = 120;

export function readRecent(): string[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(kept) ? kept.filter((x) => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

const loadGroups = async (): Promise<Group[]> => (await import('./emoji.ts')).EMOJI.map(({ group, list }) => ({
  group, items: list.split('|').map((x) => ({ emoji: x.slice(0, x.indexOf(' ')), name: x.slice(x.indexOf(' ') + 1) })),
}));

function Grid({ label, items, onPick }: Readonly<{ label: string; items: Emoji[]; onPick: (emoji: string) => void }>) {
  return (
    <Box role="group" aria-label={label}>
      <Typography variant="caption" color="text.secondary">{label}</Typography>
      <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(44px, 1fr))' }}>
        {items.map((x) => <Button key={x.emoji} aria-label={x.name} title={x.name} sx={{ minWidth: 0, minHeight: 44, p: 0, fontSize: 22 }} onClick={() => onPick(x.emoji)}>{x.emoji}</Button>)}
      </Box>
    </Box>
  );
}

/** Opens under `anchor`; `null` is closed. */
export function EmojiPicker({ anchor, onPick, onClose }: Readonly<{ anchor: HTMLElement | null; onPick: (emoji: string) => void; onClose: () => void }>) {
  return (
    <Popover open={Boolean(anchor)} anchorEl={anchor} onClose={onClose} slotProps={{ paper: { role: 'dialog', 'aria-label': t('Emoji'), sx: { width: 'min(360px, 100vw)', height: 'min(420px, 80vh)', p: 1 } } }}>
      <Choices onPick={(emoji) => {
        localStorage.setItem(KEY, JSON.stringify([emoji, ...readRecent().filter((x) => x !== emoji)].slice(0, MOST_RECENT)));
        onPick(emoji);
      }} />
    </Popover>
  );
}

function Choices({ onPick }: Readonly<{ onPick: (emoji: string) => void }>) {
  const [groups, setGroups] = useState<Group[]>([]);
  const [q, setQ] = useState('');
  const [open, setOpen] = useState(0);
  useEffect(() => { void loadGroups().then(setGroups).catch((e: unknown) => notifyError(errorMessage(e))); }, []);
  const all = useMemo(() => groups.flatMap((g) => g.items), [groups]);
  const words = q.trim().toLowerCase().split(/\s+/);
  const found = q.trim() ? all.filter((x) => words.every((w) => x.name.toLowerCase().includes(w))).slice(0, MOST_FOUND) : null;
  const recent = readRecent().flatMap((e) => all.find((x) => x.emoji === e) ?? []);
  const shown = groups[open];
  return (
    <>
      <TextField autoFocus fullWidth size="small" label={t('Search an emoji')} value={q} onChange={(e) => setQ(e.target.value)} sx={{ my: 0.5 }} />
      {found && (found.length ? <Grid label={t('Found')} items={found} onPick={onPick} /> : <Typography variant="body2" color="text.secondary">{t('No emoji has this name.')}</Typography>)}
      {!found && (
        <>
          <Box role="tablist" aria-label={t('Groups')} sx={{ display: 'flex', overflowX: 'auto' }}>
            {groups.map((g, i) => (
              <Button key={g.group} role="tab" aria-selected={i === open} aria-label={t(g.group)} title={t(g.group)} variant={i === open ? 'outlined' : 'text'} sx={{ minWidth: 40, p: 0.5, fontSize: 18 }} onClick={() => setOpen(i)}>{g.items[0]!.emoji}</Button>
            ))}
          </Box>
          {recent.length > 0 && <Grid label={t('Used last')} items={recent} onPick={onPick} />}
          {shown && <Grid label={t(shown.group)} items={shown.items} onPick={onPick} />}
        </>
      )}
    </>
  );
}
