/** What the booking page's API answers (`../../../server/src/public.rs`), and how its pages ask. Amounts are whole units of the currency. */
import { ApiError, errorMessage, formatMoney, type FormOption } from '@dashapp/platform-ui';
import { createContext, useCallback, useContext, useEffect, useState } from 'react';
import type { Rating } from '../api.ts';

export type Ask = { question: string; needed: boolean; kind: string; options: string[] };
export type Policy = { name: string; lines: string[]; text: string };
export type Person = { id: string; name: string; title: string; bio: string; photo: string | null };
export type Service = {
  id: string; name: string; category: string; description: string; image: string | null; duration: number;
  /** Minutes a visitor chooses from; none when it always takes as long. The price is for an hour then. */
  lengths: number[]; seats: number; maxGuests: number; price: number; /** Once for the booking, on top of the price. */ fee: number; perPerson: boolean; payment: string;
  approval: boolean;
  /** How many addresses one person alone may invite. */
  invites: number; place: string; online: boolean; timeZone: string; people: Person[]; questions: Ask[]; policy: Policy; until: string;
};
export type Place = { id: string; name: string; address: string; city: string; phone: string; map: string; directions: string; facilities: string[] };
export type Facts = {
  name: string; logo: boolean; headline: string; about: string; colour: string; look: 'auto' | 'light' | 'dark'; shape: 'round' | 'square'; email: string; phone: string; website: string; terms: string;
  privacyUrl: string; timeZone: string; currency: string;
  /** Said behind a price that does not hold the tax yet, such as "+ 18% GST". */
  taxExtra: string; services: Service[]; places: Place[]; serviceCategories: FormOption[]; eventCategories: FormOption[]; cancelReasons: FormOption[];
};
/** A kind of ticket of an event, with how many are left. */
export type TicketKind = { id: string; name: string; note: string; price: number; left: number };
export type EventCard = {
  id: string; title: string; category: string; description: string; image: string | null; startsAt: string; endsAt: string; closesAt: string; timeZone: string; place: string; leader: string | null; room: string | null;
  left: number; maxGuests: number; price: number; payment: string; open: boolean; interested: number; types: TicketKind[];
};
export type EventList = { total: number; pageSize: number; events: EventCard[] };
export type EventFacts = EventCard & { status: string; approval: boolean; questions: Ask[]; policy: Policy; prepare: string; /** Empty: as the booking page. */ colour: string; look: string; imageCredit: string; otherDates?: Array<{ id: string; startsAt: string }> };
export type Offer = { event: string; name: string; phone: string; guests: number; ticketType: string; until: string };
export type Mine = {
  number: string; kind: 'service' | 'event'; what: string; service: string; event: string; ticketType: string; startsAt: string; endsAt: string; timeZone: string; place: string; with: string | null; name: string; email: string; phone: string;
  guests: Array<{ name: string; code: string; qr: string[] | null; came: boolean }>; status: string; price: number; discount: number; /** The part of the price that is the cleaning fee. */ fee: number; paid: number; refunded: number; refundDue: number; payment: string; owed: number;
  holdUntil: string; payNote: string; payLink: string | null; waitTeam: boolean; canCancel: boolean; back: number; canMove: boolean; policy: Policy; prepare: string; link: string; cancelNote: string;
  /** The page of the payment gateway: whether it can be used now, and how the newest one stands. */
  payPage: { on: boolean; status: string; url: string };
  tax: number; taxName: string; taxRate: number | null;
  /** Paying by UPI: the text of the QR code (empty when it cannot be used now), and what became of the reference they gave. */
  upi: { code: string; id: string; amount: number; waiting: string | null; rejected: { reference: string; note: string } | null };
  /** Its event has a group chat. */
  chat: boolean; canRate: boolean; rating: Rating | null; invites: string[]; invitesMost: number;
  talk: Array<{ at: string; from: 'visitor' | 'team'; name: string; text: string }>;
};

/** The group chat of an event, without what the team took away; `name` is how the others see this person. */
export type GroupMessage = { id: string; name: string; text: string; team: boolean; at: string; mine: boolean; reported: boolean };
export type Group = { messages: GroupMessage[]; muted: boolean; open: boolean; name: string };

/** What a guest sees who was invited to a booking. */
export type Invite = {
  what: string; by: string; startsAt: string; endsAt: string; timeZone: string; status: string; place: Omit<Place, 'id' | 'phone' | 'facilities'> | null; with: string | null; prepare: string; link: string;
  ticket: { name: string; code: string; qr: string[] | null } | null;
};

/** An address somebody showed to be theirs; kept until the page closes. */
export type Shown = { email: string; proof: string };
export type Visit = { org: string; api: string; facts: Facts; shown: Shown | null; show: (shown: Shown) => void; worn: Worn | null; wear: (worn: Worn) => void };
export const VisitContext = createContext<Visit | null>(null);

export function useVisit() {
  const visit = useContext(VisitContext)!;
  const { currency, taxExtra } = visit.facts;
  const money = (amount: number) => formatMoney(amount, currency);
  return {
    ...visit,
    money,
    /** A price of the list, with the tax that comes on top. */
    listed: (amount: number) => [money(amount), taxExtra].filter(Boolean).join(' '),
    picture: (id: string) => `${visit.api}/pictures/${encodeURIComponent(id)}`,
    placeOf: (id: string) => visit.facts.places.find((p) => p.id === id),
  };
}

/** The organization whose booking page an address opens, or null for the portal itself. */
export const bookingOrgOf = (pathname: string): string | null => /^\/p\/([a-z0-9-]+)(\/|$)/.exec(pathname)?.[1] ?? null;

async function answer(path: string, key: string, body?: unknown): Promise<Response> {
  const write = body !== undefined;
  const response = await fetch(path, {
    method: write ? 'POST' : 'GET',
    // The private key goes in a header, so it is in no address and no log.
    headers: { accept: 'application/json', 'x-booking-key': key, ...(write && { 'x-portal-request': '1', 'content-type': 'application/json' }) },
    body: write ? JSON.stringify(body) : undefined,
  });
  if (response.ok) return response;
  const said = await response.json().catch(() => null) as { error?: string; fields?: Record<string, string> } | null;
  throw new ApiError(response.status, said?.error ?? 'This did not work. Try again in a moment.', said?.fields, said);
}

/** The look of one page: an event may have a colour and a background of its own. */
export type Worn = { path: string; colour: string; look: string };

/** Where another site is opened; its own object so that tests can watch it. */
export const browser = { leave: (url: string): void => window.location.assign(url) };

/** A call with the private key from a message. */
export const withKey = async <T>(path: string, key: string, body?: unknown): Promise<T> => (await answer(path, key, body)).json() as Promise<T>;
export const fileWithKey = async (path: string, key: string): Promise<Blob> => (await answer(path, key)).blob();

/** What the private key of an address opens, read again with `load`. */
export function useKept<T>(path: string, key: string) {
  const [data, setData] = useState<T | null>(null);
  const [problem, setProblem] = useState('');
  const load = useCallback(() => {
    setProblem('');
    withKey<T>(path, key).then(setData, (error: unknown) => setProblem(errorMessage(error)));
  }, [path, key]);
  useEffect(() => { if (key) load(); }, [key, load]);
  return { data, setData, problem, load };
}
