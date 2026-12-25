import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import * as yup from 'yup';
import { Form } from '../forms/Form.tsx';
import { FormText } from '../forms/FormFields.tsx';
import { MoreFields } from '../forms/MoreFields.tsx';
import { useSchemaForm } from '../forms/useSchemaForm.ts';
import { fieldGroups } from '../records/fieldGroups.ts';
import { renderPage } from '../testing.tsx';
import type { Field } from '../types.ts';
import { FormDrawer } from './FormDrawer.tsx';
import { DetailDrawer } from './SideDrawer.tsx';

const drawer = (onClose: () => void, more: { busy?: boolean; changed?: boolean; cancelLabel?: null } = {}) => (
  <FormDrawer title="New person" onClose={onClose} onSubmit={(event) => event.preventDefault()} {...more}>
    <input aria-label="Name" />
    <ul role="listbox"><li role="option" aria-selected="false">Red</li></ul>
  </FormDrawer>
);
const press = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const leaving = () => {
  const event = new Event('beforeunload', { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
};

describe('FormDrawer', () => {
  it('closes at once while nothing was filled in', async () => {
    const onClose = vi.fn();
    renderPage(drawer(onClose));
    expect(leaving()).toBe(false);
    await press('Cancel');
    await press('Close');
    fireEvent.keyDown(screen.getByRole('dialog', { name: 'New person' }), { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(3);
  });

  it('asks before typed input is lost, and keeps it on no', async () => {
    const onClose = vi.fn();
    renderPage(drawer(onClose));
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'Asha');
    expect(leaving()).toBe(true);
    await press('Close');
    await press('No, keep editing');
    await waitFor(() => expect(screen.queryByText('Close without saving?')).not.toBeInTheDocument());
    expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('Asha');
    expect(onClose).not.toHaveBeenCalled();
    await press('Cancel');
    await press('Yes, close');
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('counts a choice from a list, and what the form says changed', async () => {
    const onClose = vi.fn();
    const { unmount } = renderPage(drawer(onClose));
    await userEvent.click(screen.getByRole('option', { name: 'Red' }));
    await press('Cancel');
    expect(screen.getByText('Close without saving?')).toBeInTheDocument();
    unmount();
    renderPage(drawer(onClose, { changed: true }));
    await press('Cancel');
    expect(screen.getByText('Close without saving?')).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('asks once, and not at all while saving', async () => {
    const onClose = vi.fn();
    const { unmount } = renderPage(drawer(onClose, { changed: true }));
    const panel = screen.getByRole('dialog', { name: 'New person' });
    act(() => {
      fireEvent.keyDown(panel, { key: 'Escape' });
      fireEvent.keyDown(panel, { key: 'Escape' });
    });
    expect(screen.getAllByText('Close without saving?')).toHaveLength(1);
    unmount();
    renderPage(drawer(onClose, { busy: true, cancelLabel: null }));
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(onClose).not.toHaveBeenCalled();
  });
});

describe('DetailDrawer', () => {
  const panel = (onClose: () => void) => (
    <DetailDrawer open title="Candidate" onClose={onClose}>
      <input aria-label="Filter" />
      <form onSubmit={(event) => event.preventDefault()}>
        <input aria-label="Note" />
        <button type="submit">Save note</button>
      </form>
    </DetailDrawer>
  );

  it('asks only for input of a form that was not saved', async () => {
    const onClose = vi.fn();
    renderPage(panel(onClose));
    await userEvent.type(screen.getByRole('textbox', { name: 'Filter' }), 'a');
    await press('Close');
    expect(onClose).toHaveBeenCalledTimes(1);
    await userEvent.type(screen.getByRole('textbox', { name: 'Note' }), 'b');
    await press('Save note');
    await press('Close');
    expect(onClose).toHaveBeenCalledTimes(2);
    await userEvent.type(screen.getByRole('textbox', { name: 'Note' }), 'c');
    await press('Close');
    expect(screen.getByText('Close without saving?')).toBeInTheDocument();
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});

describe('MoreFields', () => {
  it('stays closed until asked, and opens by itself when a field inside is wrong', async () => {
    function Page() {
      const [wrong, setWrong] = useState(false);
      return (
        <>
          <button type="button" onClick={() => setWrong(true)}>Check</button>
          <MoreFields title="Address" description="Street and city">
            <input aria-label="City" aria-invalid={wrong} />
          </MoreFields>
        </>
      );
    }
    renderPage(<Page />);
    const summary = screen.getByRole('button', { name: /Address/ });
    expect(summary).toHaveAttribute('aria-expanded', 'false');
    await userEvent.click(summary);
    expect(summary).toHaveAttribute('aria-expanded', 'true');
    await userEvent.click(summary);
    await press('Check');
    await waitFor(() => expect(screen.getByRole('textbox', { name: 'City' })).toHaveFocus());
    expect(summary).toHaveAttribute('aria-expanded', 'true');
    await userEvent.click(summary);
    expect(summary).toHaveAttribute('aria-expanded', 'false');
  });

  it('has a name of its own when the page gives none', () => {
    renderPage(<MoreFields><span>x</span></MoreFields>);
    expect(screen.getByRole('button', { name: 'More options' })).toBeInTheDocument();
  });
});

describe('fieldGroups', () => {
  const field = (key: string, type: Field['type'], required = false): Field => ({ key, label: key, type, required });
  const keys = (fields: readonly Field[]) => fields.map((f) => f.key);

  it('keeps a short form together', () => {
    const short = [field('name', 'text', true), field('notes', 'longtext')];
    expect(fieldGroups(short, 'name')).toEqual({ first: short, groups: [] });
  });

  it('shows the required fields first and the rest by kind, lone ones with the other details', () => {
    const fields = [
      field('name', 'text'), field('stage', 'select', true), field('email', 'email'), field('city', 'text'),
      field('price', 'currency'), field('gstPercent', 'number'), field('joined', 'date'), field('notes', 'longtext'), field('files', 'file'), field('size', 'number'),
    ];
    const { first, groups } = fieldGroups(fields, 'name');
    expect(keys(first)).toEqual(['name', 'stage']);
    expect(groups.map((g) => [g.title, keys(g.fields)])).toEqual([
      ['Contact and address', ['email', 'city']],
      ['Money', ['price', 'gstPercent']],
      ['Notes and files', ['notes', 'files']],
      ['Other details', ['joined', 'size']],
    ]);
  });
});

describe('a drawer above another', () => {
  it('keeps its typing and its saving to itself', async () => {
    const outer = vi.fn();
    const save = vi.fn();
    const onClose = vi.fn();
    renderPage(
      <DetailDrawer open title="People" onClose={onClose}>
        <form onSubmit={outer}>
          <FormDrawer title="New person" onClose={() => {}} onSubmit={(event) => { event.preventDefault(); save(); }} actions={<button type="submit">Add</button>}>
            <input aria-label="Name" />
          </FormDrawer>
        </form>
      </DetailDrawer>,
    );
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'a');
    await press('Add');
    expect(save).toHaveBeenCalledOnce();
    expect(outer).not.toHaveBeenCalled();
  });

  it('does not mark the drawer below as filled in', async () => {
    const onClose = vi.fn();
    renderPage(
      <FormDrawer title="Booking" onClose={onClose} onSubmit={() => {}}>
        <FormDrawer title="New buyer" onClose={() => {}} onSubmit={() => {}}>
          <input aria-label="Name" />
        </FormDrawer>
      </FormDrawer>,
    );
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'a');
    fireEvent.click(screen.getAllByRole('button', { name: 'Close', hidden: true })[0]!);
    expect(screen.queryByText('Close without saving?')).not.toBeInTheDocument();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('closes on Escape, and is a tab stop when only a pointer could scroll it', () => {
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockReturnValue(900);
    const onClose = vi.fn();
    const { unmount } = renderPage(<FormDrawer title="Terms" onClose={onClose} onSubmit={() => {}}><p>Long text</p></FormDrawer>);
    expect(screen.getByRole('group', { name: 'Terms' })).toHaveAttribute('tabindex', '0');
    unmount();
    renderPage(<DetailDrawer open title="Person" onClose={onClose}><p>Details</p></DetailDrawer>);
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(onClose).toHaveBeenCalledOnce();
    vi.restoreAllMocks();
  });
});

describe('a saved form', () => {
  function Note() {
    const form = useSchemaForm(yup.object({ note: yup.string().required() }), { defaultValues: { note: '' }, onSubmit: () => {} });
    return <Form form={form}><FormText name="note" label="Note" /><button type="submit">Save</button></Form>;
  }

  it('is no longer unsaved input of the drawer it is in', async () => {
    const onClose = vi.fn();
    renderPage(<DetailDrawer open title="Person" onClose={onClose}><Note /></DetailDrawer>);
    await userEvent.type(screen.getByRole('textbox', { name: /Note/ }), 'Called');
    await press('Save');
    await press('Close');
    expect(onClose).toHaveBeenCalledOnce();
    expect(screen.queryByText('Close without saving?')).not.toBeInTheDocument();
  });
});

describe('MoreFields with a wrong field', () => {
  it('turns its heading into an error that does not rely on colour', () => {
    renderPage(<MoreFields title="Contact"><input aria-label="Email" aria-invalid="true" /></MoreFields>);
    expect(screen.getByRole('button', { name: /Contact\s*Has errors/ })).toHaveAttribute('aria-expanded', 'true');
  });
});
