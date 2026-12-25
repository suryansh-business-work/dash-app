/** What the Salon portal's own API answers (`../../server/src`). Moments are ISO in UTC, days `YYYY-MM-DD`, amounts in the organization's currency. */
import type { PortalRecord } from '@dashapp/platform-ui';

export type Rec<V> = Omit<PortalRecord, 'values'> & { values: V };

export type AppointmentValues = {
  number: string; client: string; clientName: string; phone?: string; branch: string; what: string; startsAt: string; endsAt: string; status: string; bookedBy: string;
  subtotal: number; discount: number; total: number; tip: number; paid: number; due: number; payment: string; notes?: string; cancelReason?: string;
};
export type Line = {
  id: string; appointment: string; service: string; what: string; staff: string; staffName: string; startsAt: string; endsAt: string; status: string; price: number; net: number; covered: string;
};
export type AppointmentPage = { appointment: Rec<AppointmentValues>; lines: Line[]; payments: Array<{ id: string; amount: number; method: string; at: string; by: string }> };

export type DayAppointment = Pick<AppointmentValues, 'number' | 'client' | 'clientName' | 'what' | 'status' | 'startsAt' | 'endsAt' | 'total' | 'due' | 'branch' | 'bookedBy'> & { id: string; lines: Line[] };
export type DayStaff = { id: string; name: string; level: string; hours: [string, string] | null };
export type DayPage = { day: string; staff: DayStaff[]; appointments: DayAppointment[] };

export type Slot = { startsAt: string; endsAt: string; total: number; staff: string[] };
export type Slots = { day: string; times: Slot[] };
export type Quote = { lines: Array<{ id: string; what: string; price: number; net: number; covered: string }>; subtotal: number; discount: number; tip: number; total: number };
export type ClientPage = { client: PortalRecord; appointments: Rec<AppointmentValues>[]; packages: PortalRecord[]; memberships: PortalRecord[] };
export type CommissionRun = { items: PortalRecord[]; total: number; skipped: string[] };
export type Settings = { slotMinutes: number; reminderHours: number; notifyClients: boolean; savedAt: string; savedBy: string };
