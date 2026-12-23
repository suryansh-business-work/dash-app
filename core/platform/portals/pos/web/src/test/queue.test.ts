import { enqueue, forget, refused, waiting } from '../queue.ts';
import type { Bill } from '../api.ts';
import { installIdb } from './fakeIdb.ts';

const bill = (clientId: string): Bill => ({ clientId, register: 'r1', lines: [], coupon: '', payments: [], customer: { name: '', phone: '', email: '' } });

describe('bills that wait for a connection', () => {
  it('are kept in order per organization, refused ones keep what the server said, and sent ones are forgotten', async () => {
    installIdb();
    await enqueue('acme', bill('a'));
    await enqueue('acme', bill('b'));
    await enqueue('other', bill('c'));
    const rows = await waiting('acme');
    expect(rows.map((r) => r.bill.clientId)).toEqual(['a', 'b']);
    await refused(rows[0]!, 'Out of stock');
    expect((await waiting('acme'))[0]!.error).toBe('Out of stock');
    await forget(rows[1]!);
    expect((await waiting('acme')).map((r) => r.bill.clientId)).toEqual(['a']);
  });

  it('say so when the browser cannot store them', async () => {
    const idb = installIdb();
    idb.fail.open = true;
    await expect(enqueue('acme', bill('a'))).rejects.toThrow('Storage is blocked.');
    idb.fail.open = false;
    await enqueue('acme', bill('b'));
    idb.fail.on = true;
    await expect(waiting('acme')).rejects.toThrow('The disk is full.');
  });
});
