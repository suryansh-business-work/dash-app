/** How a page looks with the sections as they are arranged now, saved or not: each with a word on why shoppers would not see it. */
import { errorMessage, formatMoney, Loading, request, StatusChip, useDebounced } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Paper from '@mui/material/Paper';
import Stack from '@mui/material/Stack';
import { useEffect, useMemo, useState } from 'react';
import { useShop } from '../common.tsx';
import { ShopContext, type Shop, type ShownSection } from '../store/api.ts';
import { Sections } from '../store/Sections.tsx';
import { hiddenBy, type Section } from './shape.ts';

export function Preview({ page, sections }: Readonly<{ page: string; sections: readonly Section[] }>) {
  const { api, org } = useShop();
  const body = useDebounced(JSON.stringify({ version: 0, sections }), 400);
  const [shown, setShown] = useState<ShownSection[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    const stop = new AbortController();
    request<{ sections: ShownSection[] }>(`${api}/sections/${page}/preview`, { method: 'POST', body: JSON.parse(body), signal: stop.signal })
      .then((next) => {
        setShown(next.sections);
        setProblem(null);
      }, (error: unknown) => {
        if (!stop.signal.aborted) setProblem(errorMessage(error));
      });
    return () => stop.abort();
  }, [api, page, body]);
  // What the sections need of an open shop. Nothing in here can be pressed, so nothing else is ever asked.
  const shop = useMemo(() => ({ org, saved: [], money: formatMoney, image: (id: string) => `${api}/pictures/${encodeURIComponent(id)}` }) as Partial<Shop> as Shop, [api, org]);
  if (problem) return <Alert severity="warning">{problem}</Alert>;
  if (!shown) return <Loading />;
  return (
    <Paper variant="outlined" sx={{ p: { xs: 1.5, md: 3 } }}>
      <ShopContext.Provider value={shop}>
        <Stack spacing={4}>
          {shown.map((s) => {
            const kept = sections.find((x) => x.id === s.id);
            const why = (kept && hiddenBy(kept)) ?? (s.empty ? 'Nothing to show' : null);
            return (
              <Box key={s.id}>
                {why && <Box sx={{ mb: 1 }}><StatusChip label={`Not seen by shoppers: ${why.toLowerCase()}`} tone="warn" /></Box>}
                {/* Only to look at. */}
                {!s.empty && <Box inert sx={{ opacity: why ? 0.55 : 1 }}><Sections of={[s]} /></Box>}
              </Box>
            );
          })}
        </Stack>
      </ShopContext.Provider>
    </Paper>
  );
}
