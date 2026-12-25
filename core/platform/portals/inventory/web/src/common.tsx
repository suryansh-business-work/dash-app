/** What the pages of the Inventory portal share: how a status looks, amounts with their unit, and the items to choose from. */
import { formatMoney, RecordChoice, useApi, useDesk, y, type FormOption, type PortalRecord, type Tone } from '@dashapp/platform-ui';
import type { StockItem, StockList } from './api.ts';

const TONES: Readonly<Record<string, Tone>> = { draft: 'warn', sent: 'info', partly: 'info', open: 'info', closed: 'good', cancelled: 'bad', received: 'good', returned: 'good', wasted: 'bad', submitted: 'warn', approved: 'info', rejected: 'bad', paid: 'good', invited: 'warn', active: 'good', removed: 'neutral' };
/** A record's choice as a coloured label. */
export const Choice = (props: Readonly<{ module: string; field?: string; value: unknown }>) => <RecordChoice tones={TONES} {...props} />;

export const num = (r: PortalRecord, key: string) => Number(r.values[key] ?? 0);
export const text = (r: PortalRecord, key: string) => String(r.values[key] ?? '');
/** An amount of an order or its invoice, in the currency it is in. */
export const cash = (r: PortalRecord, key: string, from = r) => formatMoney(num(r, key), text(from, 'currency') || undefined);
/** `4.5 kg`. */
export const many = (quantity: number, unit: string) => `${quantity} ${unit}`.trim();
/** A difference with its sign: `+2 kg`. */
export const change = (quantity: number, unit: string) => `${quantity > 0 ? '+' : ''}${many(quantity, unit)}`;

const some = 'Write how much, above 0.';
export const quantity = () => y.number().required(some).moreThan(0, some).max(1e9, some);

/** Every active item with its stock, in one store or all together. */
export const useStock = (store = '') => useApi<StockList>(useDesk('stock').api('stock', { store }));
export const itemOptions = (items: readonly StockItem[]): FormOption[] => items.map((i) => ({ value: i.id, label: i.sku ? `${i.name} (${i.sku})` : i.name }));
