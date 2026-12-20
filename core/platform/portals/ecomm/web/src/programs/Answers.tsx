/** What the pages of store credit, gift cards, friends, carts and postal codes share: a list the server searches and pages, its figures, and the payment methods that are real money. */
import { DataTable, request, sectionPath, StatTile, StatusChip, UrlTabs, useChoices, withQuery, type BulkAction, type DataColumn, type FetchRows } from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Box from '@mui/material/Box';
import Link from '@mui/material/Link';
import { useCallback, type ReactNode, type RefObject } from 'react';
import { Link as RouterLink } from 'react-router-dom';
import { useShop } from '../common.tsx';
import { toneOf } from '../labels.ts';

type Answer<T> = { items: T[]; total: number };
type Props<T, A> = Readonly<{
  /** The address under the shop's API, and the key of what this browser keeps of the table. */
  path: string; label: string; columns: ReadonlyArray<DataColumn<T>>;
  /** Names of the statuses (or kinds) a tab can show. */
  tabs: Record<string, string>;
  /** What is asked besides the page, the search and the status. */
  query?: Readonly<Record<string, string>>;
  /** Gets every answer, with the figures beside its rows. */
  onAnswer?: (answer: A) => void;
  reload: RefObject<(() => void) | null>; search: string; empty: string;
  onOpen?: (row: T) => void; rowLabel?: (row: T) => string; bulk?: ReadonlyArray<BulkAction<T>>;
}>;

/** One list, as it is without tabs. */
export function AnswerList<T extends { id: string }, A extends Answer<T>>({ status, path, label, columns, query: more, onAnswer, reload, search, empty, onOpen, rowLabel, bulk }: Omit<Props<T, A>, 'tabs'> & Readonly<{ status: string }>) {
  const { api } = useShop();
  const fetchRows = useCallback<FetchRows<T>>(async (query, signal) => {
    const asked = new URLSearchParams({ ...more, q: query.search, status, page: String(query.page), pageSize: String(query.pageSize) });
    const found = await request<A>(withQuery(`${api}/${path}`, asked.toString()), { signal });
    onAnswer?.(found);
    return { rows: found.items, total: found.total };
  }, [api, path, status, more, onAnswer]);
  return (
    <DataTable<T> tableId={`ecomm-${path.replace('/', '-')}-${status || 'all'}`} ariaLabel={label} columns={columns} fetchRows={fetchRows} getRowId={(r) => r.id} rowLabel={rowLabel} onRowClick={onOpen}
      bulkActions={bulk} refetchRef={reload} searchPlaceholder={search} emptyText={empty} />
  );
}

/** The list, with a tab for everything and one for every status. */
export function Answers<T extends { id: string }, A extends Answer<T>>({ tabs, ...list }: Props<T, A>) {
  return (
    <UrlTabs label={list.label} items={[{ value: 'all', label: 'All' }, ...Object.entries(tabs).map(([value, label]) => ({ value, label }))]}>
      {(tab) => <AnswerList<T, A> key={tab} {...list} status={tab === 'all' ? '' : tab} />}
    </UrlTabs>
  );
}

/** The server searches and pages these lists; it neither sorts nor filters by column. */
export const plain = <T,>(columns: ReadonlyArray<DataColumn<T>>): Array<DataColumn<T>> => columns.map((c) => ({ ...c, sortable: false, filterable: false }));

export function Chip({ labels, value }: Readonly<{ labels: Record<string, string>; value: string }>) {
  return <StatusChip label={labels[value] ?? value} tone={toneOf(value)} />;
}

/** Figures side by side. */
export function Tiles({ items }: Readonly<{ items: ReadonlyArray<{ label: string; value: ReactNode; hint?: string }> }>) {
  return (
    <Box sx={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(170px, 1fr))', gap: 1 }}>
      {items.map((i) => <StatTile key={i.label} {...i} />)}
    </Box>
  );
}

/** Says that the shop page does not offer this now, and where that is changed. */
export function Off({ children }: Readonly<{ children: ReactNode }>) {
  const { org } = useShop();
  return <Alert severity="info">{children} An owner or admin can change it in <Link component={RouterLink} to={sectionPath(org, 'settings')}>Shop settings</Link>.</Alert>;
}

const CREDIT = 'store-credit';
/** The way of a refund the gateway makes itself. */
export const ORIGINAL = 'original';
/** How money can come in or go back. Store credit is no money: it stands at the end, and only where `credit` says so. `original`: the gateway can send it back. */
export function useMethods(credit: boolean, original = false) {
  const { offered, initial, label } = useChoices('payments', 'method');
  const money = [...(original ? [{ value: ORIGINAL, label: 'Back to the card or account it came from' }] : []), ...offered().filter((o) => o.value !== CREDIT)];
  const name = label(CREDIT);
  return {
    options: credit ? [...money, { value: CREDIT, label: name === CREDIT ? 'Store credit' : name }] : money,
    first: original ? ORIGINAL : initial('cash'),
  };
}
