/** What the Bookings portal's own API answers (`../../server/src/staff.rs`). Moments are ISO in UTC, days `YYYY-MM-DD`, amounts whole units of the currency. */
import type { PortalRecord } from '@dashapp/platform-ui';

export type BookingRow = {
  id: string; number: string; kind: 'service' | 'event'; what: string; name: string; guests: number; startsAt: string; endsAt: string; timeZone: string; status: string;
  attended: number; payment: string; resource: string; with: string | null; refundDue: number;
  /** The name of its kind of ticket, at an event that has them. */
  ticketType: string;
  /** The bank's reference a visitor gave for a UPI payment that nobody checked yet, or empty. */
  upiReference: string;
};
export type EventRow = {
  id: string; title: string; startsAt: string; endsAt: string; timeZone: string; seats: number; booked: number; attended: number; waiting: number; minGuests: number; closesAt: string; missing: number; held: number;
  /** What it costs, and how much of that the bookings do not pay for. */
  cost: number; shortfall: number;
};
export type Load = { id: string; name: string; used: number; open: number };
export type Today = {
  day: string; timeZone: string; page: boolean; visits: BookingRow[]; events: EventRow[]; pending: BookingRow[]; upi: BookingRow[]; refunds: BookingRow[]; refundsDue: number; atRisk: EventRow[]; heldAtRisk: number;
  lastWeek: number; weekBefore: number; load: Load[];
};
export type CalendarEvent = Pick<EventRow, 'id' | 'title' | 'startsAt' | 'endsAt' | 'timeZone' | 'seats' | 'booked'> & { status: string };
export type Calendar = { timeZone: string; closed: string[]; visits: BookingRow[]; events: CalendarEvent[]; blocks: Block[];
  /** The free times of the service that was asked about, by day; only days that can be booked already. */
  free: Array<{ day: string; times: string[] }>;
};
/** A time that is closed for visitors. */
export type Block = { id: string; thing: string; name: string; note: string; by: string; timeZone: string; startsAt: string; endsAt: string };
export type DayPage = {
  day: string; timeZone: string; holiday: boolean; slots: Array<{ start: string; end: string; left: number }>; things: Array<{ id: string; name: string }>;
  hours: Array<{ owner: string; name: string; spans: Span[]; special: boolean; note: string | null }>; blocks: Block[];
};

export type Slot = { start: string; end: string; day: string; time: string; left: number; price: number; rule: string };
export type Slots = { from: string; until: string; timeZone: string; slots: Slot[] };
export type Quote = { each: number; people: number; rule: string; discount: number; coupon: string; fee: number; total: number; now: number;
  /** The tax in `total`, its rate in percent, and whether the price holds it already. */
  tax: number; taxRate: number; taxIncluded: boolean;
};

export type Said = { at: string; from: 'visitor' | 'team'; name: string; text: string };
export type Payment = { id: string; number: string; kind: 'payment' | 'refund'; amount: number; method: string; reference: string; note: string; tax: number; at: string };
/** A UPI payment as the visitor told it. It counts only once the team found the money. */
export type Claim = { reference: string; amount: number; at: string; status: 'waiting' | 'confirmed' | 'rejected'; by: string; note: string };
export type Rating = { stars: number; comment: string; at: string };
export type Average = { average: number; count: number };
export type Booking = {
  record: PortalRecord; guests: Array<{ name: string; code: string; came: string }>; answers: Array<{ question: string; answer: string }>; policy: { name: string; lines: string[] };
  crew: string[]; place: string | null; rule: string; fee: number; partner: string | null; waitPay: boolean; waitTeam: boolean; owed: number; kept: number; back: number; accepted: string;
  log: Array<{ at: string; by: string; what: string }>; payments: Payment[]; talk: Said[]; link: string;
  ask: { amount: number; why: string; by: string; at: string; status: 'pending' | 'approved' | 'denied' | 'withdrawn'; decidedBy: string; answer: string } | null;
  outcome: { result: string; note: string; by: string; at: string } | null;
  /** The addresses that get the invite, and how many there may be. */
  invites: string[]; invitesMost: number; claims: Claim[]; rating: Rating | null;
};

/** One question of the booking form; `options` for a choice. */
export type Question = { text: string; kind: string; options: string[]; needed: boolean };
/** One kind of ticket of an event. */
export type TicketType = { id: string; name: string; note: string; price: number; seats: number; on: boolean };
export type Plan = {
  title: string; category: string; description: string; image: string; start: string; minutes: number; place: string; leader: string; room: string; link: string; seats: number; minGuests: number;
  maxGuests: number; price: number; cost: number; payment: string; closesHours: number; policy: string; questions: string; prepare: string; public: boolean; types: TicketType[];
  /** The questions that have a kind; `questions` holds the plain lines of older events. */
  asks: Question[];
  /** The team says yes to each booking. */
  approval: boolean;
  /** No list shows it; its link opens it. */
  unlisted: boolean;
  /** The last part of its link, or empty. */
  linkName: string;
  /** The colour of its page, or empty for that of the booking page. */
  colour: string;
  /** Light, dark or as the visitor's device; empty for that of the booking page. */
  look: string;
  /** People who booked can write to each other. */
  chat: boolean;
  /** Who made the picture, or empty. */
  imageCredit: string;
};
export type EventBooking = BookingRow & { email: string; phone: string; price: number; people: Array<{ name: string; came: string }>; waitTeam: boolean };
export type Waiting = { id: string; name: string; email: string; guests: number; ticketType: string; status: string; offeredUntil: string };
export type EventPage = {
  record: PortalRecord; plan: Plan; place: string | null; leader: string | null; room: string | null; bookings: EventBooking[]; worth: number;
  /** How many of each kind of ticket are booked. */
  sold: Record<string, number>; waitlist: Waiting[]; page: string; rating: Average;
  said: Array<{ at: string; by: string; text: string; to: number }>;
};
export type Rule = { every: string; interval: number; weekdays: string[]; until: string };
export type SeriesPage = { record: PortalRecord; plan: Plan; rule: Rule; skipped: string[]; ahead: Array<{ id: string; startsAt: string; timeZone: string; booked: number; seats: number; status: string }> };

export type Span = { from: string; until: string };
export type Hours = { week: Span[][]; days: Array<{ date: string; spans: Span[]; note: string }> };
export type HoursPage = { own: boolean; hours: Hours; timeZone: string };
export type Crew = { people: string[]; rooms: string[]; equipment: string[] };

export type Settings = {
  page: boolean; name: string; headline: string; about: string; colour: string; look: string; shape: string; email: string; phone: string; website: string; terms: string; privacyUrl: string;
  timeZone: string; payNote: string; payLink: string; payOnline: boolean; holdMinutes: number; offerHours: number; reminders: number[]; whatsapp: boolean; teamEmail: string; partnerApi: boolean; seriesDays: number; version: number;
  /** Minutes until the one reminder to finish a payment; 0: none. */
  nudgeMinutes: number;
  /** Hours after a visit until people are asked for a rating; 0: never. */
  ratingHours: number;
  upiId: string; tax: { on: boolean; rate: number; included: boolean; number: string };
};
export type SettingsPage = Settings & { usedName: string; usedZone: string; address: string; canEdit: boolean };
/** How often the pages were opened and booked. */
export type Insights = {
  days: string[]; views: number[]; bookings: number[]; items: Array<{ kind: 'event' | 'service'; id: string; name: string; views: number; bookings: number; rating: Average }>;
  total: { views: number; bookings: number }; rating: Average;
};
export type LetIn = { booking: string; number: string; what: string; ticketType: string; name: string; came: number; of: number; startsAt: string; timeZone: string; unpaid: number };
/** A booking of somebody at the door who has no ticket; `to` says where a code can go, without showing the address. */
export type Found = { id: string; number: string; name: string; what: string; startsAt: string; timeZone: string; of: number; came: number; to: string[] };
/** The group chat of an event as the team sees it; `booking` is empty for a notice, `removed` says who took it away. */
export type TeamGroup = { messages: Array<{ id: string; name: string; by: string; text: string; team: boolean; at: string; booking: string; reports: number; removed: string }> };
/** A free photo of a stock service. */
export type Photo = { url: string; thumb: string; title: string; author: string; source: string };

/** The online meetings a note taker was sent to (`../../server/src/meetings.rs`). */
export type About = { module: 'bookings' | 'events'; id: string; label: string };
export type Meeting = { id: string; title: string; status: string; startsAt: string; use: string; about: About; hasNotes: boolean; openItems: number; url: string };
export type MeetingAsk = { id: string; title: string; startsAt: string; use: string; state: 'sent' | 'booked' | 'refused'; error: string; by: string; about: About };
export type Meetings = { items: Meeting[]; requests: MeetingAsk[] };
export type MeetingItem = { text: string; owner: string; due: string; done: boolean; tickedBy: string };
export type MeetingNotes = { summary: string; decisions: string[]; actionItems: MeetingItem[]; followUps: string[]; blockers: string[]; reviewedBy: string };
export type MeetingPage = { meeting: Meeting; notes: MeetingNotes | null };
