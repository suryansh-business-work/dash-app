import { mockApi, renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { definition, owner } from '../fixtures.ts';
import { EmojiPicker } from './EmojiPicker.tsx';

vi.mock('./emoji.ts', () => ({ get EMOJI() { throw new Error('The list did not arrive'); } }));

it('says when the list of emoji cannot be loaded', async () => {
  mockApi({});
  renderPage(<EmojiPicker anchor={document.body} onPick={vi.fn()} onClose={vi.fn()} />, { definition, session: owner });
  expect(await screen.findByText('The list did not arrive')).toBeInTheDocument();
});
