/** Keeps the cart and the saved products of who is signed in the same on every device. What goes wrong is tried again with the next change or visit. */
import { request } from '@dashapp/platform-ui';
import { useEffect, useRef } from 'react';
import { post, useStore } from './api.ts';
import type { Bag } from './stored.ts';

/** Several changes in a row go out as one. */
const QUIET = 800;

export function useBag(): void {
  const { api, account, saved, cart, synced, setSynced, takeBag } = useStore();
  const email = account?.email ?? '';
  const mine = JSON.stringify({ saved, cart });
  /** Whose bag was read during this visit. */
  const read = useRef('');
  const known = synced?.of === email ? synced.bag : null;
  const stranger = synced !== null && known === null;
  useEffect(() => {
    if (!email || (known === mine && read.current === email)) return undefined;
    let current = true;
    const path = `${api}/account/bag`;
    const changed = known !== null && known !== mine;
    const work = async () => {
      // What a guest gathered joins the account. What somebody else left in this browser does not.
      const send = changed || (known === null && !stranger);
      const bag = send ? await post<Bag>(path, { ...JSON.parse(mine) as Bag, join: !changed }) : await request<Bag>(path);
      // Something changed meanwhile: that is on its way already.
      if (!current) return;
      read.current = email;
      if (changed) setSynced({ of: email, bag: mine });
      else takeBag(email, bag);
    };
    const timer = setTimeout(() => void work().catch(() => undefined), changed ? QUIET : 0);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [api, email, mine, known, stranger]);
}
