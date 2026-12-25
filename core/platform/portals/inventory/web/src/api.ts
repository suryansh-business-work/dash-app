/** What the Inventory portal's own API answers (`../../server/src`). Amounts are in the organization's currency. */
import type { PortalRecord } from '@dashapp/platform-ui';

export type StockItem = {
  id: string; name: string; sku: string; barcode: string; category: string; unit: string; quantity: number; cost: number; worth: number; low: boolean; reorderAt: number | null; supplier: string;
};
export type StockList = { items: StockItem[] };
export type ItemPage = { item: PortalRecord; levels: PortalRecord[]; moves: PortalRecord[] };
export type OrderPage = { order: PortalRecord; lines: PortalRecord[]; invoices: PortalRecord[] };
export type CountPage = { count: PortalRecord; lines: PortalRecord[] };
export type Settings = { belowZero: boolean; autoOrder: boolean; lowEmail: string; tellSuppliers: boolean; savedAt: string; savedBy: string };
