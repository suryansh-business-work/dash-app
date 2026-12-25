/** What the shop page keeps in the browser: the cart, what is saved for later, the keys of orders and the shopper's details. Nothing of it is sent until they sign in or order. */
import { useCallback, useMemo, useSyncExternalStore } from 'react';
import type { Contact, Proof } from './api.ts';

export type Want = { variant: string; quantity: number };
export type OwnOrder = { number: string; key: string };
export type Bag = { saved: string[]; cart: Want[] };
/** What the account of `of` (an email) had when it was last in step with this browser: a bag as text, to compare. */
export type Synced = { of: string; bag: string };

// Also where a browser that blocks storage keeps it, until the page closes.
const memory = new Map<string, string>();
const listeners = new Set<() => void>();

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return memory.get(key) ?? null;
  }
}

function write(key: string, value: string): void {
  memory.set(key, value);
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Kept in memory.
  }
  listeners.forEach((tell) => tell());
}

function subscribe(tell: () => void): () => void {
  listeners.add(tell);
  // Another tab changed the cart.
  window.addEventListener('storage', tell);
  return () => {
    listeners.delete(tell);
    window.removeEventListener('storage', tell);
  };
}

function parsed<T>(raw: string | null, empty: T): T {
  if (!raw) return empty;
  try {
    return JSON.parse(raw) as T;
  } catch {
    return empty;
  }
}

/** One kept value: it, and a way to change it that starts from what is kept now. */
export function useKept<T>(org: string, name: string, empty: T): [T, (change: (now: T) => T) => void] {
  const key = `shop.${org}.${name}`;
  const raw = useSyncExternalStore(subscribe, () => read(key));
  const value = useMemo(() => parsed(raw, empty), [raw, empty]);
  const change = useCallback((next: (now: T) => T) => write(key, JSON.stringify(next(parsed(read(key), empty)))), [key, empty]);
  return [value, change];
}

const NO_LINES: Want[] = [];
const NO_SLUGS: string[] = [];
const NO_ORDERS: OwnOrder[] = [];
const MOST_SAVED = 60;
const MOST_SEEN = 13;

export type StoredState = {
  cart: Want[]; pieces: number; coupon: string; saved: string[]; orders: OwnOrder[]; contact: Contact | null;
  /** The code of the friend whose link was followed. */
  friend: string; setFriend: (code: string) => void;
  /** Puts what a reminder brings back in the cart, beside what is in it now. */
  refill: (lines: Want[]) => void;
  /** Puts more of a variant in the cart. */
  add: (variant: string, quantity: number) => void;
  /** How many of a variant; 0 takes it out. */
  setQuantity: (variant: string, quantity: number) => void;
  setCoupon: (code: string) => void;
  /** The subscription the cart is ordered for, '' for none. */
  subscription: string; setSubscription: (id: string) => void;
  toggleSaved: (slug: string) => void;
  /** The products looked at before, the last one first. They stay in this browser. */
  seen: string[]; look: (slug: string) => void;
  /** What proved an order that was looked up by hand, for when its shopper comes back from paying it. */
  paying: Proof | null; setPaying: (proof: Proof) => void;
  synced: Synced | null; setSynced: (synced: Synced) => void;
  /** What the account has takes the place of what is here. */
  takeBag: (of: string, bag: Bag) => void;
  /** Somebody signed out: the next person finds nothing of theirs. */
  emptyBag: () => void;
  /** An order was placed: the cart empties, its key and the shopper's details stay. */
  ordered: (order: OwnOrder, contact: Contact) => void;
};

export function useStored(org: string): StoredState {
  const [cart, setCart] = useKept(org, 'cart', NO_LINES);
  const [coupon, changeCoupon] = useKept(org, 'coupon', '');
  const [saved, setSaved] = useKept(org, 'saved', NO_SLUGS);
  const [seen, setSeen] = useKept(org, 'seen', NO_SLUGS);
  const [orders, setOrders] = useKept(org, 'orders', NO_ORDERS);
  const [contact, setContact] = useKept<Contact | null>(org, 'contact', null);
  const [subscription, changeSubscription] = useKept(org, 'subscription', '');
  const [friend, changeFriend] = useKept(org, 'friend', '');
  const [paying, changePaying] = useKept<Proof | null>(org, 'paying', null);
  const [synced, changeSynced] = useKept<Synced | null>(org, 'synced', null);
  const look = useCallback((slug: string) => setSeen((now) => [slug, ...now.filter((s) => s !== slug)].slice(0, MOST_SEEN)), [setSeen]);
  const fill = (bag: Bag, next: Synced | null) => {
    setSaved(() => bag.saved);
    setCart(() => bag.cart);
    changeSynced(() => next);
  };
  const setQuantity = (variant: string, quantity: number) => setCart((now) => (quantity > 0
    ? now.map((l) => (l.variant === variant ? { variant, quantity } : l))
    : now.filter((l) => l.variant !== variant)));
  return {
    cart, coupon, saved, seen, orders, contact, friend, subscription, synced, paying, setQuantity,
    setPaying: (proof) => changePaying(() => proof),
    setSynced: (next) => changeSynced(() => next),
    takeBag: (of, { saved: slugs, cart: lines }) => fill({ saved: slugs, cart: lines }, { of, bag: JSON.stringify({ saved: slugs, cart: lines }) }),
    emptyBag: () => {
      fill({ saved: NO_SLUGS, cart: NO_LINES }, null);
      setSeen(() => NO_SLUGS);
      changeCoupon(() => '');
      changeSubscription(() => '');
      changePaying(() => null);
    },
    setSubscription: (id) => changeSubscription(() => id),
    setFriend: (code) => changeFriend(() => code),
    refill: (lines) => setCart((now) => [...lines, ...now.filter((l) => !lines.some((b) => b.variant === l.variant))]),
    pieces: cart.reduce((sum, l) => sum + l.quantity, 0),
    add: (variant, quantity) => setCart((now) => (now.some((l) => l.variant === variant)
      ? now.map((l) => (l.variant === variant ? { variant, quantity: l.quantity + quantity } : l))
      : [...now, { variant, quantity }])),
    setCoupon: (code) => changeCoupon(() => code),
    toggleSaved: (slug) => setSaved((now) => (now.includes(slug) ? now.filter((s) => s !== slug) : [slug, ...now].slice(0, MOST_SAVED))),
    look,
    ordered: (order, details) => {
      setCart(() => NO_LINES);
      changeCoupon(() => '');
      changeSubscription(() => '');
      setOrders((now) => [order, ...now].slice(0, 50));
      setContact(() => details);
    },
  };
}
