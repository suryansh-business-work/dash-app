/** What the Dine portal's own API answers (`../../server/src`). Moments are ISO in UTC, days `YYYY-MM-DD`, amounts in the organization's currency. */
import type { PortalRecord } from '@dashapp/platform-ui';

export type Choice = { id: string; name: string; price: number };
/** Sizes (`one`: exactly one is chosen) or extras. */
export type Group = { name: string; one: boolean; choices: Choice[] };
/** A dish as guests see it; `now`: it is served at this hour. */
export type Dish = { id: string; name: string; description: string; price: number; diet: string; popular: boolean; photo: string; now: boolean; groups: Group[] };
export type Category = { id: string; name: string; dishes: Dish[] };
export type Restaurant = { id: string; name: string; address: string; phone: string; opens: string; closes: string; open: boolean };
export type GuestMenu = { restaurant: Restaurant; categories: Category[] };

export type Board = { open: PortalRecord[]; done: PortalRecord[]; taken: number };
export type OrderPage = { order: PortalRecord; lines: PortalRecord[]; tickets: PortalRecord[]; payments: PortalRecord[] };
export type Tickets = { tickets: PortalRecord[] };

export type FloorTable = {
  id: string; name: string; branch: string; area: string; seats: number; status: string; call: string; calledAt: string; code: string;
  orders: Array<{ id: string; number: string; status: string; total: number; due: number }>;
  next: { id: string; name: string; startsAt: string; guests: number } | null;
};
export type Floor = { tables: FloorTable[] };

/** A dish as the team works with it; without a recipe there is no cost. */
export type TeamDish = { id: string; name: string; category: string; diet: string; price: number; available: boolean; cost: number | null; marginPercent: number | null };
export type Free = { day: string; times: Array<{ at: string; time: string }> };

export type Settings = {
  autoAccept: boolean; taxIncluded: boolean; payOnline: boolean; cashOnDelivery: boolean; tableMinutes: number; mostGuests: number; remindHours: number; notifyGuests: boolean; savedAt: string; savedBy: string;
};

/** What a guest's phone shows after the QR code of a table. */
export type TablePage = GuestMenu & {
  table: { name: string; call: string }; payOnline: boolean; currency: string;
  orders: Array<{ id: string; number: string; status: string; items: string; total: number; due: number; page: { status: string; url: string } | null }>;
};

/** What DashApp gets of the orders of its food app; the same for every business. */
export type MarketTerms = { percent: number; savedAt: string; savedBy: string };
type MarketSum = { orders: number; sales: number; commission: number; currency: string };
export type MarketStatement = MarketSum & { month: string; rows: Array<{ id: string; number: string; closedAt: string; sales: number; percent: number; commission: number }> };
export type MarketTotals = { month: string; organizations: Array<MarketSum & { org: string; name: string }> };
