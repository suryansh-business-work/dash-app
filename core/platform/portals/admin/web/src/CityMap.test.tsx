import { renderPage } from '@dashapp/platform-ui/testing';
import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { CityMap } from './CityMap.tsx';
import { owner } from './fixtures.ts';

describe('City map', () => {
  it('draws a dot for each city that has a point, and names the others', () => {
    renderPage(<CityMap cities={[{ label: 'Pune', count: 1, lat: 18.5, lon: 73.9 }, { label: 'Delhi', count: 3, lat: 28.6, lon: 77.2 }, { label: 'Goa', count: 2, lat: null, lon: null }]} />, { session: owner });
    expect(screen.getByText('Pune: 1 member')).toBeInTheDocument();
    expect(screen.getByText('Delhi: 3 members')).toBeInTheDocument();
    expect(screen.getByText('Not on the map: Goa (2).')).toBeInTheDocument();
  });

  it('says what to do when no city has a point', () => {
    renderPage(<CityMap cities={[{ label: 'Goa', count: 2, lat: null, lon: 73 }]} />, { session: owner });
    expect(screen.getByText(/^No city matches a place/)).toBeInTheDocument();
    expect(screen.queryByText(/Not on the map/)).not.toBeInTheDocument();
  });
});
