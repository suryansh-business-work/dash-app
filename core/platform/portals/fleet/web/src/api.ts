/** What the Fleet portal's own API answers (`../../server/src`). Moments are ISO in UTC, amounts in the organization's currency, distances in kilometres. */
import type { PortalRecord } from '@dashapp/platform-ui';

export type Rider = { id: string; name: string; phone: string; vehicle: string; duty: string; seenAt: string; lat: number | null; lng: number | null; cash: number; rating: number; jobs: number };
export type Board = { live: PortalRecord[]; done: PortalRecord[]; riders: Rider[] };
/** A stop; owners and admins also get the code of a drop. */
export type Stop = PortalRecord & { code?: string };
export type JobPage = { job: PortalRecord; stops: Stop[]; offers: PortalRecord[] };
export type Quote = { zone: string; outside: boolean; km: number; price: number; minutes: number };
export type LiveMap = { riders: Rider[]; stops: Array<{ id: string; job: string; name: string; kind: string; lat: number; lng: number }> };

export type Offer = { id: string; number: string; away: number; km: number; pay: number; cod: number; until: string; stops: Array<{ kind: string; name: string; address: string }> };
export type RideJob = { id: string; number: string; status: string; note: string; dueAt: string; ready: boolean; km: number; cod: number; stops: PortalRecord[] };
/** The day of the rider who is signed in. */
export type Ride = {
  rider: { id: string; name: string; duty: string; vehicle: string; rating: number; cash: number };
  offers: Offer[]; jobs: RideJob[]; proof: string; today: number; open: number;
};

export type Settings = {
  autoOffer: boolean; offerSeconds: number; mostJobs: number; radiusKm: number; proof: string; payPerJob: number; payPerKm: number; payFailed: boolean; notifyCustomers: boolean; savedAt: string; savedBy: string;
};

/** For somebody who is no rider. */
export type NoRide = { rider: null };

/** What a customer sees behind the link of their delivery. */
export type Track = {
  number: string; status: string; dueAt: string; closedAt: string; drops: number; left: number; rated: boolean; minutes?: number | null; to?: { lat: number | null; lng: number | null };
  rider: { name: string; phone: string; vehicle: string; rating: number; lat?: number | null; lng?: number | null; seenAt?: string } | null;
};
