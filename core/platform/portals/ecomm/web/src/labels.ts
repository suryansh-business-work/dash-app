import { msg, type Tone } from '@dashapp/platform-ui';

/** The colour of a status, whichever record it is on. */
const TONES: Record<string, Tone> = {
  // Orders
  pending: 'warn', paid: 'info', packed: 'info', shipped: 'info', delivered: 'good', cancelled: 'bad',
  // Payment
  unpaid: 'warn', 'partly-paid': 'warn', 'partly-refunded': 'warn',
  // Parcels
  booked: 'info', 'picked-up': 'info', 'in-transit': 'info', 'out-for-delivery': 'info', 'failed-delivery': 'warn', returning: 'warn', returned: 'bad', lost: 'bad', failed: 'bad',
  booking: 'bad', pickup: 'warn', delivery: 'warn', back: 'warn', 'on-the-way': 'info', 'with-courier': 'warn',
  // Returns
  requested: 'warn', approved: 'info', received: 'info', refunded: 'good', rejected: 'bad',
  // Products and their stock
  active: 'good', 'in-stock': 'good', 'low-stock': 'warn', 'out-of-stock': 'bad',
  // Reviews
  published: 'good',
  // Gift cards, carts and friends
  waiting: 'warn', scheduled: 'info', open: 'warn', reminded: 'info', ordered: 'good', joined: 'info', rewarded: 'good', refused: 'bad',
  // Warehouses
  ready: 'good',
  // Sellers
  changes: 'warn', suspended: 'warn', removed: 'bad', notice: 'info', done: 'good',
  // Subscriptions
  paused: 'warn', failing: 'bad',
  // Online payments
  authorised: 'info', processing: 'info', review: 'bad',
};
export const toneOf = (status: string): Tone => TONES[status] ?? 'neutral';

export const STOCK_LABELS: Record<string, string> = { 'in-stock': 'In stock', 'low-stock': 'Low stock', 'out-of-stock': 'Out of stock', 'not-tracked': 'Not tracked' };

export const CREDIT_LABELS: Record<string, string> = {
  given: msg('Given'), taken: msg('Taken away'), refund: msg('Refund'), 'gift-card': msg('Gift card'), referral: msg('Friend who bought'), used: msg('Used'), 'given-back': msg('Given back'), expired: msg('Ran out'),
};
export const GIFT_LABELS: Record<string, string> = { waiting: 'Waiting for payment', printed: 'On paper, not sold', scheduled: 'Sent later', active: 'Can be used', used: 'Used', expired: 'Ran out', cancelled: 'Cancelled' };
/** Tries to pay at the gateway, and refunds through it. */
export const ONLINE_LABELS: Record<string, string> = {
  waiting: 'Waits for the gateway', open: 'Being paid', authorised: 'Reserved', paid: 'Paid', failed: 'Failed', ended: 'Not paid', review: 'Needs a look', processing: 'On its way', refunded: 'Given back',
};
export const CART_LABELS: Record<string, string> = { open: 'Left behind', reminded: 'Reminded', ordered: 'Ordered', stopped: 'No more emails' };
export const SUBSCRIPTION_LABELS: Record<string, string> = { active: msg('Active'), paused: msg('Paused'), failing: msg('Could not be ordered'), cancelled: msg('Cancelled') };
export const CASE_LABELS: Record<string, string> = { booking: 'Not booked', pickup: 'Not fetched', delivery: 'Could not be delivered', back: 'Coming back' };
export const COD_LABELS: Record<string, string> = { 'on-the-way': 'On the way', 'with-courier': 'With the courier', received: 'Received' };
export const FRIEND_LABELS: Record<string, string> = { joined: 'Signed up', rewarded: 'Bought', refused: 'Not counted' };
/** Whether the courier fetches parcels at a warehouse. */
export const COURIER_LABELS: Record<string, string> = { '': 'Not registered', ready: 'Registered', waiting: 'The courier checks it', failed: 'Could not be registered' };
