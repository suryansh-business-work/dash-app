/**
 * A street map with a circle or an area on it and points inside. "Map search" takes the clicks beside the points: they
 * put the circle's middle there, or add a corner of the area being drawn. Picked points are filled.
 */
import Box from '@mui/material/Box';
import { useTheme } from '@mui/material/styles';
import L from 'leaflet';
import 'leaflet/dist/leaflet.css';
import { useEffect, useRef } from 'react';

export type Point = { lat: number; lng: number };
export type PinTone = 'warning' | 'info' | 'success' | 'secondary' | 'error';
export type Pin = Point & { key: string; name: string; picked: boolean; tone?: PinTone };

export type AreaMapProps = Readonly<{
  /** Where the map looks; it moves when this changes. */
  look: Point & { zoom: number };
  /** The circle, or the corners drawn so far. */
  middle: Point | null;
  radiusKm: number;
  corners: readonly Point[];
  pins: readonly Pin[];
  label?: string;
  onPoint?: (p: Point) => void;
  onPin: (key: string) => void;
}>;

export default function AreaMap({ look, middle, radiusKm, corners, pins, label = 'Map to search', onPoint, onPin }: AreaMapProps) {
  const box = useRef<HTMLDivElement>(null);
  const map = useRef<L.Map | null>(null);
  const drawn = useRef<L.LayerGroup | null>(null);
  const tell = useRef({ onPoint, onPin });
  const { palette } = useTheme();
  useEffect(() => {
    tell.current = { onPoint, onPin };
  });
  useEffect(() => {
    const m = L.map(box.current!, { scrollWheelZoom: true });
    // The tile server wants to know which site asks; the pages' own policy would not say.
    L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', { attribution: '© OpenStreetMap', maxZoom: 19, referrerPolicy: 'strict-origin' }).addTo(m);
    m.on('click', (e) => tell.current.onPoint?.({ lat: e.latlng.lat, lng: e.latlng.wrap().lng }));
    map.current = m;
    drawn.current = L.layerGroup().addTo(m);
    return () => {
      m.remove();
    };
  }, []);
  useEffect(() => {
    map.current!.setView([look.lat, look.lng], look.zoom);
  }, [look]);
  useEffect(() => {
    const layer = drawn.current!;
    layer.clearLayers();
    const line = { color: palette.primary.main, weight: 2, fillOpacity: 0.08, interactive: false };
    if (middle) L.circle([middle.lat, middle.lng], { ...line, radius: radiusKm * 1000 }).addTo(layer);
    if (corners.length > 0) {
      L.polygon(corners.map((c): [number, number] => [c.lat, c.lng]), line).addTo(layer);
      for (const c of corners) L.circleMarker([c.lat, c.lng], { ...line, radius: 4, fillOpacity: 1 }).addTo(layer);
    }
    for (const p of pins) {
      // The name is somebody else's text: a tooltip takes it as an element, never as HTML.
      const name = document.createElement('span');
      name.textContent = p.name;
      L.circleMarker([p.lat, p.lng], { radius: 8, color: palette[p.tone ?? 'warning'].main, weight: 3, fillOpacity: p.picked ? 0.9 : 0.2, bubblingMouseEvents: false })
        .bindTooltip(name)
        .on('click', () => tell.current.onPin(p.key))
        .addTo(layer);
    }
  }, [middle, radiusKm, corners, pins, palette]);
  return <Box ref={box} role="application" aria-label={label} sx={{ height: { xs: 320, md: 460 }, borderRadius: 1, zIndex: 0 }} />;
}
