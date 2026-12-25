import { Box, Button, Chip, Stack, Typography } from '@mui/material';
import { useCallback, useState } from 'react';
import type { PastNotice } from '../../shared/api.ts';
import { t } from '../../shared/texts.ts';
import { useAction, useApp, useCall, useLoad } from '../bridge.tsx';
import { momentOf } from '../format.ts';
import { Empty, ErrorLine, Loading, Section } from '../kit/layout.tsx';

/** The server gives this many at a time; fewer means that there are no older ones. */
const PAGE = 50;

/** Every announcement to the person, also those that were seen, the newest first. */
export function NoticeList() {
  const { notices } = useApp();
  const call = useCall();
  // One that came or was put away changes the list.
  const first = useLoad(useCallback(() => call('notices.list', { before: null }), [call]), notices.length);
  return (
    <Section title={t('notice.list')}>
      <Loading from={first}>{(list) => (list.length > 0 ? <Notices key={list[0]!.id} first={list} /> : <Empty text={t('notice.none')} />)}</Loading>
    </Section>
  );
}

function Notices({ first }: Readonly<{ first: readonly PastNotice[] }>) {
  const zone = useApp().account!.person.timeZone;
  const call = useCall();
  const { busy, error, run } = useAction();
  const [older, setOlder] = useState<readonly PastNotice[]>([]);
  const [more, setMore] = useState(first.length >= PAGE);
  const all = [...first, ...older];
  const load = async () => {
    const next = await call('notices.list', { before: all.at(-1)!.at });
    setOlder([...older, ...next]);
    setMore(next.length >= PAGE);
  };
  return (
    <Stack spacing={2}>
      <Box component="ul" sx={{ m: 0, p: 0, listStyle: 'none', display: 'grid', gap: 2 }}>
        {all.map(({ id, title, text, from, at, seen }) => (
          <Box component="li" key={id} sx={{ borderLeft: 2, borderColor: seen ? 'divider' : 'primary.main', pl: 1.5 }}>
            <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
              <Typography sx={{ fontWeight: 600 }}>{title}</Typography>
              {!seen && <Chip size="small" label={t('notice.new')} />}
            </Stack>
            <Typography sx={{ whiteSpace: 'pre-line' }}>{text}</Typography>
            <Typography variant="body2" sx={{ color: 'text.secondary' }}>{t('notice.from', { name: from })} · {momentOf(at, zone)}</Typography>
          </Box>
        ))}
      </Box>
      <ErrorLine text={error} />
      {more && <Box><Button loading={busy} onClick={() => void run(load)}>{t('notice.older')}</Button></Box>}
    </Stack>
  );
}
