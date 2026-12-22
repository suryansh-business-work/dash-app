/** What the Laundry portal's own API answers (`../../server/src/team.rs` and the modules it calls). Moments are ISO in UTC, days `YYYY-MM-DD`, amounts in the organization's currency. */
import type { PortalRecord } from '@dashapp/platform-ui';

/** A record of one of the portal's modules, with its values typed. */
export type Rec<V> = Omit<PortalRecord, 'values'> & { values: V };

export type ItemValues = {
  tag: string; order: string; garment: string; fabric?: string; service: string; color?: string; brand?: string; stage: string; branch?: string; batch?: string; worker?: string;
  price: number; weightKg: number; remarks?: string[]; express: boolean;
};
export type OrderValues = {
  number: string; customer: string; customerName: string; phone?: string; email?: string; branch: string; status: string; express: boolean; pieces: number; weightKg: number; dueAt?: string;
  subtotal: number; discount: number; quotaValue: number; total: number; paid: number; due: number; payment: string; pickupAt?: string; deliveryAt?: string; address?: string; trackCode?: string; notes?: string;
};
export type IssueValues = { title: string; item: string; order?: string; kind: string; stage?: string; severity?: string; status: string; worker?: string; compensation?: number; deduction?: number; notes?: string };

export type Payment = { amount: number; method: string; by: string; at: string };
export type OrderPage = { order: Rec<OrderValues>; items: Rec<ItemValues>[]; payments: Payment[] };
export type TakenIn = { order: Rec<OrderValues>; items: Rec<ItemValues>[] };

/** One move of a piece (`_laundry_scans`). */
export type Move = { tag: string; from: string; to: string; act: string; by: string; machine: string; batch: string; note: string; at: string };
export type TagPage = { item: Rec<ItemValues>; history: Move[]; issues: Rec<IssueValues>[] };
export type Scanned = { item: Rec<ItemValues>; from: string; to: string; order: Rec<OrderValues> | null };

export type QuotePiece = { line: number; garment: string; service: string; fabric: string; price: number; weightKg: number; covered: boolean; garmentName: string; serviceName: string; fabricName: string };
export type Quote = {
  pieces: QuotePiece[]; weightKg: number; subtotal: number; quotaValue: number; discount: number; total: number; hours: number; package: { piecesLeft: number; kgLeft: number } | null;
};

export type Queue = { total: number; items: Array<ItemValues & { id: string }> };
export type Load = {
  stages: Array<{ stage: string; pieces: number; kg: number; express: number }>;
  machines: Array<{ stage: string; pieces: number; kg: number; machines: number; working: number; hours: number | null }>;
  overdue: Array<{ id: string; number: string; dueAt: string; customer: string }>;
  dueByTomorrow: number; dailyCapacity: number; overCapacity: boolean;
};

export type Finished = { batch: PortalRecord; moved: number; used: Array<{ name: string; qty: number; unit: string; left: number }> };

export type Stop = { id: string; seq: number; order: string; number: string; kind: string; name: string; phone: string; address: string; due: number; status: string; note: string };
export type TripPage = { trip: PortalRecord; stops: Stop[] };
export type Planned = { trips: PortalRecord[]; unplaced: Array<{ id: string; number: string; why: string }> };

export type TransferPage = { transfer: PortalRecord; pieces: Array<{ tag: string; stage: string; branch: string; id: string }> };
export type Received = { transfer: PortalRecord; missing: string[] };

export type Settings = {
  stageRates: Record<string, number>; expressFactor: number; stopRate: number; reworkPenalty: number; pointsPer100: number; alertEmail: string; notifyCustomers: boolean; trackingUrl: string;
  savedAt: string; savedBy: string;
};

export type Advice = { stages: string[]; maxTemp: number; warnings: string[]; customerNote: string };
export type Reported = { issue: Rec<IssueValues>; item: Rec<ItemValues> };
export type Handed = { handed: number; order: Rec<OrderValues> | null };
export type WageRun = { items: PortalRecord[]; total: number };
