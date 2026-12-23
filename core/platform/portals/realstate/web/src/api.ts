/** What the Realstate portal's own API answers (`../../server/src/routes.rs`). Amounts are whole rupees, days `YYYY-MM-DD`. */
import type { PortalRecord } from '@dashapp/platform-ui';

export type UnitCard = {
  id: string; number: string; floor: number; status: string; kind: string; configuration: string; carpetArea: number; facing: string; price: number;
  heldBy: string; holdUntil: string; holdNote: string; who: string | null; booking: string;
};
export type Inventory = {
  project: { id: string; name: string; code: string; towers: string[] };
  towers: Array<{ name: string; floors: Array<{ floor: number; units: UnitCard[] }> }>;
  counts: Record<string, number>; worth: Record<string, number>; total: number;
};

export type UnitMatch = {
  id: string; score: number; why: string[]; number: string; project: string; projectId: string; tower: string; floor: number; configuration: string; kind: string;
  carpetArea: number; facing: string; price: number; status: string;
};
export type BuyerMatch = { id: string; score: number; why: string[]; name: string; phone: string; email: string; stage: string; budgetMax: number; assignedTo: string };
export type ForBuyer = { buyer: { id: string; name: string }; matches: UnitMatch[] };
export type ForUnit = { unit: { id: string; number: string; price: number }; matches: BuyerMatch[] };

export type Row = { what: string; amount: number; text: string };
export type Ask = { unit: string; buyer: string; plan: string; discount: number; discountReason: string; leaveOut: string[] };
export type Line = { charge: string; name: string; part: string; optional: boolean; amount: number; gst: number };
export type Preview = Record<string, unknown> & { rows: Row[]; lines: Line[]; total: number; discountPercent: number; needsApproval: boolean; unitStatus: string };
export type Quote = {
  record: PortalRecord; rows: Row[]; ask: Ask;
  unit: { id: string; number: string; status: string; holdFor: string } | null; buyer: { id: string; name: string; email: string } | null;
};

export type Named = { id: string; name: string; email: string; phone: string } | null;
export type Step = { at: string; by: string; what: string };
export type Booking = {
  record: PortalRecord;
  detail: { allottedOn: string; agreementOn: string; registeredOn: string; cancelledOn: string; keysTo: string; forfeited: number; brokeragePaidOn: string; log: Step[] };
  unit: Named; project: Named; buyer: Named; partner: Named; plan: Named; dues: PortalRecord[]; receipts: PortalRecord[]; snags: PortalRecord[];
};

export type Collections = {
  dueNow: number; overdue: number; next30: number; toDemand: number; collectedThisMonth: number;
  buckets: Array<{ days: string; amount: number }>;
  escrow: Array<{ project: string; name: string; collected: number; inEscrow: number; required: number; short: number }>;
  defaulters: Array<{ booking: string; number: string; buyer: string; overdue: number; days: number }>;
  recent: PortalRecord[];
};
export type Loan = {
  id: string; version: number; number: string; buyer: string; unit: string; loanStatus: string; loanBank: string; loanAmount: number; loanDisbursed: number;
  loanReference: string; loanContact: string; agreementValue: number; outstanding: number;
};
export type Handover = {
  id: string; number: string; status: string; buyer: string; unit: string; left: number; snags: number; possessionOn: string; handedOverOn: string; ready: boolean; blockers: string[];
};
export type Stock = {
  project: { id: string; name: string };
  rows: Array<{ material: string; measure: string; ordered: number; received: number; issued: number; returned: number; inStock: number; waiting: number }>;
};

export type Settings = {
  holdHours: number; holdsPerBuyer: number; leadDays: number; discountLimit: number; quoteDays: number; demandDays: number; reminderDays: number[]; poLimit: number;
  teamEmail: string; company: string; address: string; signatory: string; version: number; leadKeySet: boolean;
};
