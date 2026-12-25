/** Bills on hold: a cart put aside for a while, and the list to take one up again from. */
import { errorMessage, FormDialog, FormText, notifyError, notifySuccess, rules, useApi, useSchemaForm, y, type InferType } from '@dashapp/platform-ui';
import Button from '@mui/material/Button';
import Dialog from '@mui/material/Dialog';
import DialogActions from '@mui/material/DialogActions';
import DialogContent from '@mui/material/DialogContent';
import type { Held, TakenUp } from './api.ts';
import { Line, Lines, Loaded, money, send, useDesk } from './common.tsx';

export const holdSchema = y.object({ label: rules.text(100) });

export function HoldDialog({ bill, name, onClose, done }: Readonly<{ bill: object; name: string; onClose: () => void; done: () => void }>) {
  const desk = useDesk();
  const form = useSchemaForm(holdSchema, {
    defaultValues: { label: name },
    onSubmit: async (v: InferType<typeof holdSchema>) => {
      await send('POST', desk.url('holds'), { ...bill, label: v.label });
      notifySuccess('The bill is on hold.');
      done();
      onClose();
    },
  });
  return (
    <FormDialog form={form} title="Put this bill on hold" description="Serve the next customer and take it up again later, at any register." submitLabel="Hold" onClose={onClose}>
      <FormText name="label" label="Known as" hint="Something to know it by, like a name or a blue shirt" />
    </FormDialog>
  );
}

export function HeldBills({ onTake, onClose }: Readonly<{ onTake: (bill: TakenUp) => void; onClose: () => void }>) {
  const desk = useDesk();
  const list = useApi<{ holds: Held[] }>(desk.url('holds'));
  const act = async (id: string, what: 'resume' | 'discard') => {
    try {
      const bill = await send<TakenUp>('POST', desk.url(`holds/${id}/${what}`));
      if (what === 'resume') onTake(bill);
      else list.reload();
    } catch (e) {
      notifyError(errorMessage(e));
      list.reload();
    }
  };
  return (
    <Dialog open onClose={onClose} fullWidth>
      <DialogContent>
        <Loaded state={list}>
          {({ holds }) => (
            <Lines title="Bills on hold" empty="No bill is on hold.">
              {holds.map((h) => (
                <Line
                  key={h.id} main={`${h.values.label} · ${money(h.values.total)}`} detail={`${h.values.items} · ${new Date(h.values.heldAt).toLocaleTimeString()}`}
                  end={<><Button variant="contained" onClick={() => void act(h.id, 'resume')}>Take up</Button><Button color="error" onClick={() => void act(h.id, 'discard')}>Discard</Button></>}
                />
              ))}
            </Lines>
          )}
        </Loaded>
      </DialogContent>
      <DialogActions><Button onClick={onClose}>Close</Button></DialogActions>
    </Dialog>
  );
}
