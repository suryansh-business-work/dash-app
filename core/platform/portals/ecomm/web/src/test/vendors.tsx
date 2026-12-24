/** Test data of the seller pages. */
import type { Place, Removal, Request, Rules, Seller, SellerOrder } from '../vendors/types.ts';
import { home } from './fixtures.tsx';

export const AT = '2026-12-01T10:00:00Z';
export const link = (change: Partial<Seller['connect']['courier']> = {}) => ({ mode: 'shop', name: '', trackingUrl: '', note: '', status: 'none', answer: '', at: null, ...change });
export const rules: Rules = { agreement: 'Sell honestly.', version: 2, papersNeeded: 1, noticeDays: 7, couriers: false };
export const figures = { orders: 3, units: 5, sales: 500, commission: 50, payout: 450, open: 1 };

export const seller = (change: Partial<Seller & { rules: Rules }> = {}): Seller & { rules: Rules } => ({
  id: 's1', name: 'Zed Ceramics', status: 'approved', users: ['sofia@acme.com'], commission: 10, visible: true,
  profile: { legalName: 'Zed Private Limited', taxId: 'T-1', website: 'https://zed.example.com', about: 'Hand made mugs and plates for the home' }, address: { ...home, name: 'Sofia Zed', phone: '9876543210' },
  papers: [{ kind: 'GST certificate', number: '27AAA', note: 'Original' }], step: 4, submittedAt: AT, note: 'Welcome', consent: { version: 2, at: AT, by: 'sofia@acme.com' }, reviewedAt: AT, createdAt: AT,
  history: [{ at: AT, by: 'olga@acme.com', kind: 'added', text: 'Added by the shop' }, { at: AT, by: 'sofia@acme.com', kind: 'sent', text: 'Sent the application' }],
  connect: { courier: link(), gateway: link() }, staffNote: 'Good', reviewedBy: 'olga@acme.com', figures, products: 2, rules, ...change,
});
/** A seller that has done nothing yet. */
export const bare = (change: Partial<Seller & { rules: Rules }> = {}) => seller({
  id: 's2', name: 'Tom Tools', status: 'draft', users: [], visible: false, profile: { legalName: '', taxId: '', website: '', about: '' }, address: { name: '', phone: '', line1: '', line2: '', city: '', region: '', postalCode: '', country: '' },
  papers: [], consent: null, submittedAt: null, note: '', staffNote: '', history: [], figures: undefined, products: undefined, ...change,
});

export const order = (change: Partial<SellerOrder> = {}): SellerOrder => ({
  id: 'o1', number: 'ORD-1001', status: 'paid', createdAt: AT, customer: 'Asha Rao', delivery: { ...home, phone: '9876543210' },
  lines: [{ product: 'p1', title: 'Mug (L)', sku: 'ZM', quantity: 2, price: 100, total: 200 }], total: 200, commission: 20, payout: 180, fulfil: null, canShip: true, cod: false, ...change,
});

export const request = (change: Partial<Request> = {}): Request => ({
  id: 'r1', vendor: 's1', vendorName: 'Zed Ceramics', kind: 'new', product: '', title: 'Hand made mug', status: 'pending', note: '', createdAt: AT, createdBy: 'sofia@acme.com', decidedAt: null, decidedBy: '', commission: null,
  input: { values: { name: 'Hand made mug', description: 'Blue', returnable: true }, variants: [{ sku: 'ZM', price: 100, stock: 10 }, {}] }, ...change,
});
export const place = (change: Partial<Place> = {}): Place => ({
  id: 'pl1', vendor: 's1', vendorName: 'Zed Ceramics', name: 'Workshop', address: { ...home, name: 'Sofia Zed', phone: '9876543210' }, email: 'ship@zed.example.com', pincodes: ['411001', '411002'], status: 'pending', note: '',
  approvedBefore: false, decidedAt: null, decidedBy: '', codes: 2, ...change,
});
export const removal = (change: Partial<Removal> = {}): Removal => ({
  id: 'x1', vendor: 's1', vendorName: 'Zed Ceramics', kind: 'product', product: 'p1', title: 'Mug', reason: 'Not made any more', status: 'requested', requestedBy: 'sofia@acme.com', requestedAt: AT, decidedBy: '', decidedAt: null,
  note: '', noticeDays: 7, dueAt: null, blocked: 0, doneAt: null, openOrders: 2, ...change,
});
