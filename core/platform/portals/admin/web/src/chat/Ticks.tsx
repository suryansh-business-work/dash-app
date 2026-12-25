/** Under one's own message: sent, delivered or seen, and in a channel by how many. */
import { t } from '@dashapp/platform-ui';
import Box from '@mui/material/Box';
import Tooltip from '@mui/material/Tooltip';
import { type Mark, type Message, nameOf, type Person } from './api.ts';

const reached = (until: string | null, at: string) => Boolean(until) && Date.parse(until!) >= Date.parse(at);

/** Who of the others has read the message, and whom it has reached. */
export function progress(m: Message, others: string[], marks: Mark[]) {
  const done = (key: 'readAt' | 'gotAt') => others.filter((email) => marks.some((k) => k.email === email && reached(k[key], m.at)));
  return { seen: done('readAt'), got: done('gotAt') };
}

export function Ticks({ m, others, marks, people }: Readonly<{ m: Message; others: string[]; marks: Mark[]; people: Person[] }>) {
  if (others.length === 0) return null;
  const { seen, got } = progress(m, others, marks);
  const all = seen.length === others.length;
  let said = t('Sent');
  if (all) said = t('Seen');
  else if (seen.length > 0) said = t('Seen by {{n}} of {{all}}', { n: seen.length, all: others.length });
  else if (got.length > 0) said = got.length === others.length ? t('Delivered') : t('Delivered to {{n}} of {{all}}', { n: got.length, all: others.length });
  const who = seen.map((email) => nameOf(people, email)).join(', ');
  return (
    <Tooltip title={who ? t('Seen by {{who}}', { who }) : ''}>
      <Box component="span" sx={{ color: all ? 'primary.main' : 'text.secondary', whiteSpace: 'nowrap' }}>
        {' · '}<span aria-hidden>{got.length > 0 ? '✓✓' : '✓'}</span>{` ${said}`}
      </Box>
    </Tooltip>
  );
}
