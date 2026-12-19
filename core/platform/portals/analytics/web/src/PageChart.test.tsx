import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { savedFiles, show, toast } from './fixtures.ts';
import { PageChart, WithImage } from './PageChart.tsx';

const shots = vi.hoisted(() => ({ domToBlob: vi.fn() }));
vi.mock('modern-screenshot', () => ({ domToBlob: shots.domToBlob }));
vi.mock('react-chartjs-2', () => ({ Line: () => null, Bar: () => null }));

const save = (name: string) => userEvent.click(screen.getByRole('button', { name: `Save as an image: ${name}` }));

describe('PageChart', () => {
  beforeEach(() => { shots.domToBlob.mockReset().mockResolvedValue(new Blob(['png'])); });

  it('saves a chart of a page as an image', async () => {
    const files = savedFiles();
    show(<PageChart title="Visits" labels={['1 Dec', '2 Dec']} series={[{ key: 'visits', label: 'Visits', data: [1, 2] }]} />);
    await save('Visits');
    await waitFor(() => expect(files).toHaveLength(1));
    const drawn = shots.domToBlob.mock.calls[0]![0] as HTMLElement;
    expect(drawn).toHaveTextContent('Visits');
    expect(drawn).not.toHaveTextContent('Save as an image');
  });

  it('saves only the part that is meant, and says when it cannot', async () => {
    savedFiles();
    show(<WithImage name="Cohorts" part="table"><p>Scrolls</p><table><tbody><tr><td>50%</td></tr></tbody></table></WithImage>);
    await save('Cohorts');
    await waitFor(() => expect((shots.domToBlob.mock.calls[0]![0] as HTMLElement).tagName).toBe('TABLE'));
    shots.domToBlob.mockRejectedValue(new Error('Too large'));
    await save('Cohorts');
    await toast('Could not make the image: Too large');
  });
});
