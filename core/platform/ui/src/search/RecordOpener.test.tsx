import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useLocation } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse, renderPage } from '../testing.tsx';
import { definition } from '../test/fixtures.ts';
import { RecordOpener } from './RecordOpener.tsx';

const changed = vi.hoisted(() => vi.fn());
vi.mock('../engine/happened.ts', () => ({ recordsChanged: changed }));
vi.mock('../records/RecordDialog.tsx', () => ({
  RecordDialog: ({ onClose, onSaved }: { onClose: () => void; onSaved: () => void }) => (
    <div role="dialog"><button onClick={onClose}>Close it</button><button onClick={onSaved}>Save it</button></div>
  ),
}));

function Where() {
  const l = useLocation();
  return <output data-testid="where">{l.pathname}{l.search}</output>;
}

const deal = { id: 'd1', values: { name: 'Blue Cafe deal' }, createdAt: '', updatedAt: '', createdBy: '', updatedBy: '', version: 1, deletedAt: null, source: null };
const open = () => {
  vi.stubGlobal('fetch', vi.fn(async () => jsonResponse(deal)));
  renderPage(<><RecordOpener /><Where /></>, { definition, path: '/o/acme/deals?openRecord=deals%3Ad1' });
};

afterEach(() => { vi.unstubAllGlobals(); changed.mockClear(); });

describe('RecordOpener dialog', () => {
  it('drops the address part when the dialog is closed', async () => {
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Close it' }));
    await waitFor(() => expect(screen.getByTestId('where')).not.toHaveTextContent('openRecord'));
    expect(changed).not.toHaveBeenCalled();
  });

  it('drops the address part and tells the module when the record is saved', async () => {
    open();
    await userEvent.click(await screen.findByRole('button', { name: 'Save it' }));
    await waitFor(() => expect(screen.getByTestId('where')).not.toHaveTextContent('openRecord'));
    expect(changed).toHaveBeenCalledWith('deals');
  });
});
