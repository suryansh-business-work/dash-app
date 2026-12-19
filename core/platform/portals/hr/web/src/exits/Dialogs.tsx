/** Starts an exit, and moves one to another stage. */
import { dates, FormAutocomplete, FormDate, FormDialog, FormSelect, FormSwitch, FormText, useChoices, useSchemaForm } from '@dashapp/platform-ui';
import { num, text, type Rec } from '../api.ts';
import { tellAccess } from '../people/access.ts';
import { peopleOptions, Row } from '../common.tsx';
import { moveExit, moveSchema, stageName, startExit, startSchema, WITHDRAWN, type Exit } from './api.ts';


export function StartExitDialog({ org, people, onClose, onDone }: Readonly<{ org: string; people: Rec[]; onClose: () => void; onDone: (made: Exit) => void }>) {
  const types = useChoices('employees', 'exitType');
  const form = useSchemaForm(startSchema, {
    defaultValues: { employeeId: '', resignedOn: dates.todayKey(), exitType: types.initial('resignation'), reason: '' },
    onSubmit: async (values) => onDone(await startExit(org, values)),
  });
  const working = people.filter((p) => ['active', 'onboarding'].includes(text(p, 'status')));
  return (
    <FormDialog title="Start an exit" description="Nothing changes on their record until you approve it with a last working day." submitLabel="Start" busyLabel="Starting…" form={form} onClose={onClose}>
      <FormAutocomplete name="employeeId" label="Employee" required options={peopleOptions(working)} />
      <Row>
        <FormDate name="resignedOn" label="They told you on" required max={dates.todayKey()} />
        <FormSelect name="exitType" label="Exit type" required options={types.offered()} />
      </Row>
      <FormText name="reason" label="Reason" multiline minRows={2} />
    </FormDialog>
  );
}

const ABOUT: Record<string, string> = {
  approved: 'They serve notice until the last working day. Employee and manager are told.',
  clearance: 'Handover, equipment and access are sorted out.',
  settlement: 'The last salary and dues are worked out.',
  exited: 'Their case is closed. This needs the last working day to be over and all equipment to be back.',
  withdrawn: 'They stay. A recorded exit is cancelled.',
};

type MoveProps = Readonly<{ org: string; exit: Exit; stage: string; people: Rec[]; onClose: () => void; onDone: (moved: Exit) => void }>;

export function MoveDialog({ org, exit, stage, people, onClose, onDone }: MoveProps) {
  const person = people.find((p) => p.id === exit.employeeId);
  const others = people.filter((p) => p.id !== exit.employeeId && p.values.status !== 'exited');
  const reports = people.filter((p) => text(p, 'manager') === exit.employeeId && p.values.status !== 'exited').length;
  const approving = stage === 'approved' && !exit.lastDay;
  const form = useSchemaForm(moveSchema(stage, exit, reports > 0), {
    // The notice period gives the last working day, until someone chooses another one.
    defaultValues: { note: '', exitDate: dates.addDays(exit.resignedOn, num(person, 'noticePeriodDays') ?? 0), eligibleForRehire: true, handOverTo: '', removeAccess: true },
    onSubmit: async (values) => {
      const moved = await moveExit(org, exit, { stage, ...values });
      tellAccess(moved);
      onDone(moved);
    },
  });
  const withdrawing = stage === WITHDRAWN;
  return (
    <FormDialog
      title={withdrawing ? `${exit.employeeName} stays` : `Move to “${stageName(stage)}”`} description={ABOUT[stage]} danger={stage === 'exited'}
      submitLabel={withdrawing ? 'Withdraw the exit' : approving ? 'Approve' : 'Move'} busyLabel="Saving…" form={form} onClose={onClose}
    >
      {approving && (
        <>
          <FormDate name="exitDate" label="Last working day" required min={exit.resignedOn} hint="Worked out from the notice period. A day before today ends the employment now." />
          {reports > 0 && <FormAutocomplete name="handOverTo" label="Their reports go to" required options={peopleOptions(others)} hint={`Direct reports of ${exit.employeeName}: ${reports}.`} />}
          <FormSwitch name="eligibleForRehire" label="Can be hired again" />
          <FormSwitch name="removeAccess" label="Ask Admin to remove their account" hint="On the last working day. Admin decides." />
        </>
      )}
      <FormText name="note" label={withdrawing ? 'Why they stay' : 'Note'} required={withdrawing} multiline minRows={2} />
    </FormDialog>
  );
}
