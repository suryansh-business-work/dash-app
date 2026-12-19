/** The warehouses of the shop as its pages know them, and the field that picks one. */
import { FormSelect, useApi } from '@dashapp/platform-ui';
import type { Address } from '../api.ts';
import { useShop } from '../common.tsx';

export type Warehouse = {
  id: string; name: string;
  /** What the courier calls the address. */
  pickup: string; address: Address; email: string;
  /** What names no warehouse lies here. */
  main: boolean;
  /** Whether the courier knows it, a key of COURIER_LABELS, and what it said. */
  courier: string; note: string;
  /** The courier was asked and did not answer yet. */
  waiting: boolean; products: number;
};
export type Warehouses = { items: Warehouse[] };

/** Where products lie, at `warehouse` of the form. A shop without warehouses is not asked. */
export function FormWarehouse({ none }: Readonly<{ none: string }>) {
  const { api } = useShop();
  const items = useApi<Warehouses>(`${api}/warehouses`).data?.items ?? [];
  if (!items.length) return null;
  return <FormSelect name="warehouse" label="Warehouse" size="small" none={none} hint="Where couriers fetch it." options={items.map((w) => ({ value: w.id, label: w.name }))} />;
}
