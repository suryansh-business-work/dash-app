/** Everything that costs less than before, with a tab for each step the shop chose: at least 10% off, at least 20%. */
import { useApi } from '@dashapp/platform-ui';
import Pagination from '@mui/material/Pagination';
import Stack from '@mui/material/Stack';
import Tab from '@mui/material/Tab';
import Tabs from '@mui/material/Tabs';
import Typography from '@mui/material/Typography';
import { useSearchParams } from 'react-router-dom';
import { useStore, type Listing, type ShownSection } from './api.ts';
import { useTitle } from './head.ts';
import { Cards, Nothing, Shown, Title } from './parts.tsx';
import { Sections } from './Sections.tsx';

type Step = { off: number; count: number };

function Reduced({ off, page, onPage }: Readonly<{ off: number; page: number; onPage: (page: number) => void }>) {
  const { api } = useStore();
  const state = useApi<Listing>(`${api}/products?sale=${off || 1}&page=${page}`);
  return (
    <Shown state={state}>
      {(data) => (
        <Stack spacing={2}>
          <Typography role="status">{data.total === 1 ? '1 product' : `${data.total} products`}</Typography>
          <Cards products={data.items} label="Deals" />
          {data.pages > 1 && <Pagination count={data.pages} page={data.page} sx={{ alignSelf: 'center' }} onChange={(_, next) => onPage(next)} />}
        </Stack>
      )}
    </Shown>
  );
}

export function DealsPage() {
  const { api } = useStore();
  const [query, setQuery] = useSearchParams();
  const state = useApi<{ tabs: Step[]; sections: ShownSection[] }>(`${api}/deals`);
  useTitle('Deals', { at: '/deals' });
  const go = (off: number, page = 1) => setQuery({ ...(off > 0 && { off: String(off) }), ...(page > 1 && { page: String(page) }) });
  return (
    <Shown state={state}>
      {({ tabs, sections }) => {
        // An old link may name a step that is gone.
        const off = tabs.find((t) => String(t.off) === query.get('off'))?.off ?? 0;
        if (!tabs.length) return <><Sections of={sections} /><Nothing title="Deals" text="Nothing is reduced at the moment." /></>;
        return (
          <Stack spacing={2}>
            <Title text="Everything that costs less than before.">Deals</Title>
            {sections.length > 0 && <Sections of={sections} />}
            <Tabs value={off} onChange={(_, next: number) => go(next)} variant="scrollable" allowScrollButtonsMobile aria-label="How much is off">
              {tabs.map((t) => <Tab key={t.off} value={t.off} label={`${t.off ? `${t.off}% off or more` : 'All deals'} (${t.count})`} />)}
            </Tabs>
            <Reduced key={off} off={off} page={Math.max(1, Number(query.get('page')) || 1)} onPage={(page) => go(off, page)} />
          </Stack>
        );
      }}
    </Shown>
  );
}
